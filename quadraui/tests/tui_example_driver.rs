//! End-to-end tests for the shipping TUI examples, driven in-process by
//! [`TuiDriver`]. Each test instantiates the *same* backend-agnostic
//! `AppLogic` impl the corresponding `tui_*` example runs, scripts real
//! [`quadraui::UiEvent`]s through it, and asserts on the rendered screen
//! — no TTY / pty required.
//!
//! The example app code is pulled in via the canonical `#[path]` include
//! (the same trick `examples/*.rs` use), so these tests exercise the
//! exact code a user runs, not a test-only copy.
#![cfg(feature = "tui")]

use quadraui::primitives::tab_bar::TabBarSubPart;
use quadraui::tui::testing::{driver_with_shell, TuiDriver};
use quadraui::{
    Backend, ButtonMask, FieldKind, Key, Modifiers, NamedKey, Point, Reaction, UiEvent,
};

#[path = "../examples/common/shell_app.rs"]
mod shell_app_ex;
use shell_app_ex::ShellApp as ShellAppEx;

// `hello.rs` has no `examples/common/` module by design —
// it's the single-file "hello world" onboarding is supposed to have. Its
// own `fn main()` comes along for the ride under this `#[path]` include
// (the same trick used everywhere else in this file) and is never called
// from the test binary, hence `#[allow(dead_code)]`.
#[path = "../examples/hello.rs"]
#[allow(dead_code)]
mod hello_ex;
use hello_ex::Hello;

// `tui_commands_demo.rs` also has no `examples/common/` module: its
// point is that one `AppLogic` serves the interactive runner, a live
// control channel and the `--json` CLI helper with no per-entrypoint
// code, so there is no second backend runner to share a shape with. It
// needs the `control` feature for `quadraui::control::cli`, and its own
// `fn main()` rides along unused under the `#[path]` include.
#[cfg(feature = "control")]
#[path = "../examples/tui_commands_demo.rs"]
#[allow(dead_code)]
mod tui_commands_demo_ex;

// `tui_mcp_demo.rs` is the reference example for `quadraui-mcp`'s crate
// doc ("Driving a quadraui app from an agent"): it starts a real
// `quadraui-mcp` server on a Unix socket alongside its interactive TUI.
// It needs `control` for the same reason `tui_commands_demo.rs` does,
// plus this crate's `quadraui-mcp` dev-dependency for `quadraui_mcp`
// itself — see that dependency's own comment in `Cargo.toml` for why a
// dev-dependency can point back at this crate without a real cycle. Its
// own `fn main()` rides along unused under the `#[path]` include.
#[cfg(feature = "control")]
#[path = "../examples/tui_mcp_demo.rs"]
#[allow(dead_code)]
mod tui_mcp_demo_ex;

// `tui_editor_syntax.rs` also has no `examples/common/` module: unlike
// `tui_editor_widget.rs` it needs the optional `syntax` feature
// (`quadraui_syntax::SyntaxLanguage`), and its two sessions, each its own
// `EditorWidget`, have no reason to share a type with a GTK sibling this
// issue doesn't ship. Its own `fn main()` rides along unused under the
// `#[path]` include.
#[cfg(feature = "syntax")]
#[path = "../examples/tui_editor_syntax.rs"]
#[allow(dead_code)]
mod tui_editor_syntax_ex;

#[path = "../examples/common/toolbar_app.rs"]
mod toolbar_app;
use toolbar_app::ToolbarApp;

#[path = "../examples/common/toolbar_button_size_demo.rs"]
mod toolbar_button_size_demo;
use toolbar_button_size_demo::ToolbarButtonSizeDemo;

#[path = "../examples/common/toolbar_combo_demo.rs"]
mod toolbar_combo_demo;
use toolbar_combo_demo::ToolbarComboDemo;

#[path = "../examples/common/toolbar_split_demo.rs"]
mod toolbar_split_demo;
use toolbar_split_demo::ToolbarSplitDemo;
#[path = "../examples/common/toolbar_stack_demo.rs"]
mod toolbar_stack_demo;
use toolbar_stack_demo::ToolbarStackDemo;

#[path = "../examples/common/toolbar_overflow_demo.rs"]
mod toolbar_overflow_demo;
use toolbar_overflow_demo::ToolbarOverflowDemo;

#[path = "../examples/common/activity_style_demo.rs"]
mod activity_style_demo;
#[path = "../examples/common/ai_transcript.rs"]
mod ai_transcript;
#[path = "../examples/common/appshell_demo.rs"]
mod appshell_demo;
#[path = "../examples/common/bottom_panel_demo.rs"]
mod bottom_panel_demo;
#[path = "../examples/common/canvas_app.rs"]
mod canvas_app;
#[path = "../examples/common/canvas_regions_demo.rs"]
mod canvas_regions_demo;
#[path = "../examples/common/canvas_shapes_app.rs"]
mod canvas_shapes_app;
#[path = "../examples/common/caret_shape_demo.rs"]
mod caret_shape_demo;
#[path = "../examples/common/cascade_titlebar.rs"]
mod cascade_titlebar;
#[path = "../examples/common/cell_grid_demo.rs"]
mod cell_grid_demo;
#[path = "../examples/common/codicon_tree_demo.rs"]
mod codicon_tree_demo;
// `ChartApp::last_chart_rect` is write-only in the shared example source
// (see `examples/common/chart_app.rs`) — `examples/common/mod.rs` blankets
// its whole tree with `#![allow(dead_code)]` when the example binaries
// pull it in, but that attribute doesn't reach this file's own `#[path]`
// include of the same source, so it needs a local opt-out here too.
#[path = "../examples/common/chart_app.rs"]
#[allow(dead_code)]
mod chart_app;
#[path = "../examples/common/chat_demo.rs"]
mod chat_demo;
#[path = "../examples/common/clipboard_demo.rs"]
mod clipboard_demo;
#[path = "../examples/common/command_line_selection_demo.rs"]
mod command_line_selection_demo;
#[path = "../examples/common/container_chrome.rs"]
mod container_chrome_ex;
#[path = "../examples/common/container_click.rs"]
mod container_click_ex;
#[path = "../examples/common/context_menu_anchor_demo.rs"]
mod context_menu_anchor_demo;
#[path = "../examples/common/context_menu_style_demo.rs"]
mod context_menu_style_demo;
#[path = "../examples/common/controls.rs"]
mod controls;
#[path = "../examples/common/data_table_app.rs"]
mod data_table_app;
#[path = "../examples/common/data_table_editing_demo.rs"]
mod data_table_editing_demo;
use data_table_editing_demo::DataTableEditingApp;
#[path = "../examples/common/data_table_text_transform_demo.rs"]
mod data_table_text_transform_demo;
#[path = "../examples/common/db_client_app.rs"]
mod db_client_app;
#[path = "../examples/common/demo.rs"]
mod demo;
#[path = "../examples/common/dialog_table_demo.rs"]
mod dialog_table_demo;
#[path = "../examples/common/diff_view_demo.rs"]
mod diff_view_demo;
#[path = "../examples/common/editor_decorations.rs"]
mod editor_decorations_ex;
#[path = "../examples/common/editor_embed_demo.rs"]
mod editor_embed_demo;
use editor_embed_demo::EditorEmbedApp;
#[path = "../examples/common/editor_widget.rs"]
mod editor_widget_ex;
#[path = "../examples/common/file_dialog_demo.rs"]
mod file_dialog_demo;
#[path = "../examples/common/file_picker_app.rs"]
mod file_picker_app;
#[path = "../examples/common/find_replace_app.rs"]
mod find_replace_app;
#[path = "../examples/common/float_app.rs"]
mod float_app;
// `LEFT_ID`/`RIGHT_ID`/`STATUS_ID` are consumed below, but the demo's own
// `focus_label`/`Default` impl aren't — `examples/common/mod.rs`'s blanket
// `#![allow(dead_code)]` doesn't reach this file's `#[path]` include.
#[path = "../examples/common/focus_demo.rs"]
#[allow(dead_code)]
mod focus_demo;
#[path = "../examples/common/folder_picker_app.rs"]
mod folder_picker_app;
#[path = "../examples/common/form_all_fields.rs"]
mod form_all_fields;
#[path = "../examples/common/form_combo_box.rs"]
mod form_combo_box;
#[path = "../examples/common/form_control_width.rs"]
mod form_control_width;
#[path = "../examples/common/form_date_picker.rs"]
mod form_date_picker;
#[path = "../examples/common/form_dialog_demo.rs"]
mod form_dialog_demo;
#[path = "../examples/common/form_dropdown.rs"]
mod form_dropdown;
#[path = "../examples/common/form_groups.rs"]
mod form_groups;
#[path = "../examples/common/form_label_placement.rs"]
mod form_label_placement;
#[path = "../examples/common/form_scroll.rs"]
mod form_scroll;
#[path = "../examples/common/form_spacing.rs"]
mod form_spacing;
#[path = "../examples/common/form_visibility.rs"]
mod form_visibility;
#[path = "../examples/common/frame_demo.rs"]
mod frame_demo;
#[path = "../examples/common/full_chrome_demo.rs"]
mod full_chrome_demo;
#[path = "../examples/common/grid.rs"]
mod grid;
#[path = "../examples/common/help_layer_demo.rs"]
mod help_layer_demo;
#[path = "../examples/common/hscroll_editor.rs"]
mod hscroll_editor;
#[path = "../examples/common/image_app.rs"]
mod image_app;
#[path = "../examples/common/indicators_app.rs"]
mod indicators_app;
#[path = "../examples/common/learner_aids_demo.rs"]
mod learner_aids_demo;
use learner_aids_demo::LearnerAidsDemo;
#[path = "../examples/common/markdown_demo.rs"]
mod markdown_demo;
#[path = "../examples/common/menu_bar_app.rs"]
mod menu_bar_app;
#[path = "../examples/common/message_dialog_app.rs"]
mod message_dialog_app;
#[path = "../examples/common/message_dialog_demo.rs"]
mod message_dialog_demo;
#[path = "../examples/common/message_list_demo.rs"]
mod message_list_demo;
#[path = "../examples/common/mini_app.rs"]
mod mini_app;
#[path = "../examples/common/minimap_app.rs"]
mod minimap_app;
#[path = "../examples/common/modal_focus_demo.rs"]
mod modal_focus_demo;
#[path = "../examples/common/modal_occlusion_demo.rs"]
mod modal_occlusion_demo;
#[path = "../examples/common/multi_tree.rs"]
mod multi_tree;
#[path = "../examples/common/palette_dual_mode_app.rs"]
mod palette_dual_mode_app;
#[path = "../examples/common/pipeline_app.rs"]
mod pipeline_app;
#[path = "../examples/common/platform_seams_demo.rs"]
mod platform_seams_demo;
#[path = "../examples/common/ribbon_demo.rs"]
mod ribbon_demo;
#[path = "../examples/common/search_panel.rs"]
mod search_panel;
#[path = "../examples/common/selection_app.rs"]
mod selection_app;
#[path = "../examples/common/shell_menu_demo.rs"]
mod shell_menu_demo;
#[path = "../examples/common/sidebar_panel_app.rs"]
mod sidebar_panel_app;
#[path = "../examples/common/sidebar_panel_body_demo.rs"]
mod sidebar_panel_body_demo;
#[path = "../examples/common/sidebar_reveal_demo.rs"]
mod sidebar_reveal_demo;
#[path = "../examples/common/split_app.rs"]
mod split_app;
#[path = "../examples/common/split_tree_app.rs"]
mod split_tree_app;
#[path = "../examples/common/status_bar_priority_demo.rs"]
mod status_bar_priority_demo;
#[path = "../examples/common/style_classes_demo.rs"]
mod style_classes_demo;
#[path = "../examples/common/submenu_app.rs"]
mod submenu_app;
#[path = "../examples/common/switch_style_demo.rs"]
mod switch_style_demo;
#[path = "../examples/common/tab_bar_overflow_demo.rs"]
mod tab_bar_overflow_demo;
#[path = "../examples/common/tab_bar_reorder_demo.rs"]
mod tab_bar_reorder_demo;
#[path = "../examples/common/tab_chrome_demo.rs"]
mod tab_chrome_demo;
#[path = "../examples/common/tab_group_demo.rs"]
mod tab_group_demo;
#[path = "../examples/common/tab_icons_demo.rs"]
#[allow(dead_code)]
mod tab_icons_demo;
#[path = "../examples/common/tab_mnemonics_demo.rs"]
mod tab_mnemonics_demo;
#[path = "../examples/common/text_display_wrap_demo.rs"]
mod text_display_wrap_demo;
#[path = "../examples/common/text_input_demo.rs"]
mod text_input_demo;
#[path = "../examples/common/text_transform_demo.rs"]
mod text_transform_demo;
#[path = "../examples/common/toast_actions_app.rs"]
mod toast_actions_app;
#[path = "../examples/common/toast_app.rs"]
mod toast_app;
#[path = "../examples/common/tooltip_demo.rs"]
mod tooltip_demo;
#[path = "../examples/common/tree_row_actions_demo.rs"]
mod tree_row_actions_demo;
#[path = "../examples/common/tree_table_text_transform_demo.rs"]
mod tree_table_text_transform_demo;
#[path = "../examples/common/tree_text_transform_demo.rs"]
mod tree_text_transform_demo;
#[path = "../examples/common/wide_tab_bar_demo.rs"]
mod wide_tab_bar_demo;
#[path = "../examples/common/window_control_demo.rs"]
mod window_control_demo;
// `BACKLOG` / `INITIAL` are read by some of this file's tests and not
// others; `examples/common/mod.rs`'s blanket `#![allow(dead_code)]`
// doesn't reach a `#[path]` include, so opt out locally (same as
// `chart_app` above).
#[path = "../examples/common/workspace_demo.rs"]
#[allow(dead_code)]
mod workspace_demo;

use activity_style_demo::ActivityStyleDemo;
use ai_transcript::AiTranscript;
use appshell_demo::AppShellDemo;
use bottom_panel_demo::BottomPanelDemo;
use canvas_app::CanvasApp;
use canvas_regions_demo::CanvasRegionsDemo;
use canvas_shapes_app::CanvasShapesApp;
use caret_shape_demo::CaretShapeDemo;
use cascade_titlebar::CascadeTitlebarApp;
use cell_grid_demo::CellGridDemo;
use chart_app::ChartApp;
use chat_demo::ChatDemo;
use clipboard_demo::ClipboardDemo;
use codicon_tree_demo::CodiconTreeDemo;
use command_line_selection_demo::CommandLineSelectionDemo;
use context_menu_anchor_demo::ContextMenuAnchorDemo;
use context_menu_style_demo::ContextMenuStyleDemo;
use controls::ControlsApp;
use data_table_app::DataTableApp;
use data_table_text_transform_demo::DataTableTextTransformDemo;
use db_client_app::DbClientApp;
use demo::AppState;
use dialog_table_demo::DialogTableDemo;
use diff_view_demo::DiffViewApp;
use file_dialog_demo::FileDialogDemo;
use file_picker_app::FilePickerApp;
use find_replace_app::FindReplaceApp;
use float_app::FloatApp;
use focus_demo::{FocusDemo, LEFT_ID, RIGHT_ID, STATUS_ID};
use folder_picker_app::FolderPickerApp;
use form_all_fields::FormAllFieldsApp;
use form_combo_box::FormComboBoxApp;
use form_control_width::FormControlWidthApp;
use form_date_picker::FormDatePickerApp;
use form_dialog_demo::FormDialogApp;
use form_dropdown::FormDropdownApp;
use form_groups::FormGroupsApp;
use form_label_placement::FormLabelPlacementApp;
use form_scroll::FormScrollApp;
use form_spacing::FormSpacingApp;
use form_visibility::FormVisibilityApp;
use frame_demo::FrameDemo;
use full_chrome_demo::FullChromeDemo;
use grid::GridApp;
use help_layer_demo::HelpLayerDemo;
use hscroll_editor::HScrollEditor;
use image_app::ImageApp;
use indicators_app::IndicatorsApp;
use markdown_demo::MarkdownDemo;
use menu_bar_app::MenuBarApp;
use message_dialog_app::MessageDialogApp;
use message_dialog_demo::MessageDialogDemo;
use message_list_demo::MessageListApp;
use mini_app::MiniApp;
use minimap_app::MinimapApp;
use modal_focus_demo::ModalFocusDemo;
use modal_occlusion_demo::ModalOcclusionDemo;
use multi_tree::DebugSidebar;
use palette_dual_mode_app::PaletteDualModeApp;
use pipeline_app::PipelineApp;
use platform_seams_demo::PlatformSeamsDemo;
use ribbon_demo::RibbonDemo;
use search_panel::SearchPanelApp;
use selection_app::SelectionDemo;
use shell_menu_demo::ShellMenuDemo;
use sidebar_panel_app::SidebarPanelApp;
use sidebar_panel_body_demo::SidebarPanelBodyDemo;
use sidebar_reveal_demo::SidebarRevealDemo;
use split_app::SplitApp;
use split_tree_app::SplitTreeApp;
use status_bar_priority_demo::StatusBarPriorityDemo;
use style_classes_demo::StyleClassesDemo;
use submenu_app::SubmenuApp;
use switch_style_demo::SwitchStyleDemo;
use tab_bar_overflow_demo::TabBarOverflowDemo;
use tab_bar_reorder_demo::TabBarReorderDemo;
use tab_chrome_demo::TabChromeDemo;
use tab_group_demo::TabGroupDemo;
use tab_icons_demo::TabIconsDemo;
use tab_mnemonics_demo::TabMnemonicsDemo;
use text_display_wrap_demo::{TextDisplayWrapDemo, TAIL_MARKER};
use text_input_demo::TextInputDemo;
use text_transform_demo::TextTransformDemo;
use toast_actions_app::ToastActionsApp;
use toast_app::ToastApp;
use tooltip_demo::TooltipDemo;
use tree_row_actions_demo::TreeRowActionsDemo;
use tree_table_text_transform_demo::TreeTableTextTransformDemo;
use tree_text_transform_demo::TreeTextTransformDemo;
use wide_tab_bar_demo::WideTabBarDemo;
use window_control_demo::WindowControlDemo;
use workspace_demo::WorkspaceDemo;

// ─── PipelineApp: mouse + keyboard + reset ──────────────────────────────────

#[test]
fn pipeline_initial_screen_paints_stages_and_hint() {
    let driver = TuiDriver::new(PipelineApp::new(), 100, 30);
    let screen = driver.screen();
    assert!(driver.screen_contains("Checkout"), "stages:\n{screen}");
    assert!(driver.screen_contains("Deploy"), "stages:\n{screen}");
    assert!(driver.screen_contains("Enter"), "status hint:\n{screen}");
}

#[test]
fn pipeline_pressing_q_exits() {
    let mut driver = TuiDriver::new(PipelineApp::new(), 100, 30);
    assert!(!driver.exited());
    driver.type_char('q');
    assert!(driver.exited(), "'q' should make the app exit");
}

#[test]
fn pipeline_pressing_r_resets_status_message() {
    let mut driver = TuiDriver::new(PipelineApp::new(), 100, 30);
    driver.press_named(NamedKey::Right);
    driver.type_char('r');
    assert!(
        driver.screen_contains("Reset"),
        "after 'r' the status bar should read Reset:\n{}",
        driver.screen()
    );
}

#[test]
fn pipeline_clicking_a_stage_action_routes_the_click() {
    // A click round-trips paint → hit_test → handle → state → re-render,
    // with NO escape-sequence math — we hand the driver the backend
    // coordinates of the painted "Go" (Deploy/stage-3) action button.
    let mut driver = TuiDriver::new(PipelineApp::new(), 100, 30);
    let before = driver.screen();

    let (x, y) = driver
        .find("Go")
        .unwrap_or_else(|| panic!("Go action button not painted:\n{before}"));
    driver.click(x, y);

    let after = driver.screen();
    assert_ne!(before, after, "clicking a stage should change the screen");
    // PipelineApp writes "Action on stage 3: Deploy" (action) or
    // "Selected stage 3: Deploy" (body) — both name stage 3.
    assert!(
        after.contains("stage 3"),
        "clicking the Deploy action should update the status to mention stage 3:\n{after}"
    );
}

// ─── MiniApp: minimal keyboard counter ──────────────────────────────────────

#[test]
fn mini_counts_keystrokes_and_records_last_key() {
    let mut driver = TuiDriver::new(MiniApp::new(), 100, 40);
    assert!(
        driver.screen_contains("quadraui::run demo"),
        "title segment:\n{}",
        driver.screen()
    );
    driver.type_char('a');
    driver.type_char('b');
    assert!(
        driver.screen_contains("keys: 2"),
        "key counter should read 2:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("last: b"),
        "last-key segment should read 'b':\n{}",
        driver.screen()
    );
}

#[test]
fn mini_q_exits() {
    let mut driver = TuiDriver::new(MiniApp::new(), 100, 40);
    driver.type_char('q');
    assert!(driver.exited());
}

/// `tui_app`'s bare-bones AppLogic renders cleanly (title segment +
/// quit hint painted, no panic) and exits on Ctrl-Q. `MiniApp::handle`
/// matches `Key::Char('q')` alone — it destructures only the `key` field
/// out of `UiEvent::KeyPressed { key, .. }`, so the `..` silently drops
/// whatever `modifiers` the event carries. That makes plain `q` (already
/// covered by `mini_q_exits` above) and Ctrl-Q take the exact same exit
/// path today; this test pins that modifier-agnostic contract for Ctrl-Q
/// specifically; a future change that started matching on `modifiers.ctrl`
/// to require the combo (or that gated the char match some other way)
/// would break it.
#[test]
fn mini_renders_cleanly_and_ctrl_q_exits() {
    let mut driver = TuiDriver::new(MiniApp::new(), 100, 40);
    let screen = driver.screen();
    assert!(
        driver.screen_contains("quadraui::run demo"),
        "title segment should render cleanly on the first frame:\n{screen}"
    );
    assert!(
        driver.screen_contains("press any key"),
        "quit hint should render cleanly on the first frame:\n{screen}"
    );
    assert!(!driver.exited());

    let reaction = driver.ctrl_char('q');
    assert_eq!(reaction, Reaction::Exit, "Ctrl-Q should exit");
    assert!(driver.exited(), "Ctrl-Q should make the app exit");
}

// ─── Hello: the standalone `examples/hello.rs` onboarding app ──────────────
//
// Unlike every other app in this file, `Hello` has no `examples/common/`
// module — see the `#[path = "../examples/hello.rs"]` include above.
//
// `Hello` is a `ShellApp` (the canonical path — see the module doc on
// `examples/hello.rs`), so these drive it through `driver_with_shell` — the
// same stack `quadraui::tui::shell_runner::run_with_shell` uses at runtime —
// instead of `TuiDriver::new`, which only accepts `AppLogic`.

fn hello_driver(width: u16, height: u16) -> TuiDriver<impl quadraui::AppLogic> {
    driver_with_shell(Hello { keys_pressed: 0 }, Hello::config(), width, height)
}

#[test]
fn hello_renders_the_greeting_and_quit_hint_on_the_first_frame() {
    let driver = hello_driver(100, 10);
    let screen = driver.screen();
    assert!(
        driver.screen_contains("Hello, quadraui!"),
        "greeting segment should render cleanly on the first frame:\n{screen}"
    );
    assert!(
        driver.screen_contains("keys: 0"),
        "counter should start at 0:\n{screen}"
    );
    assert!(
        driver.screen_contains("q to quit"),
        "quit hint should render cleanly on the first frame:\n{screen}"
    );
}

/// The status bar's rect comes from `ShellLayout::status_bar_bounds` —
/// computed by the shell, not by any viewport arithmetic in
/// `examples/hello.rs` itself — and still anchors to the bottom row of the
/// viewport the way the primitive's own doc says a status bar should.
#[test]
fn hello_status_bar_anchors_to_the_last_row_via_shell_layout() {
    let driver = hello_driver(100, 10);
    let (_, y) = driver
        .find("Hello, quadraui!")
        .expect("greeting should be painted somewhere on screen");
    assert_eq!(
        y.floor() as u16,
        9,
        "the shell-computed status bar should anchor to the last row \
         (row 9) of a 10-row viewport:\n{}",
        driver.screen()
    );
}

#[test]
fn hello_counts_keystrokes() {
    let mut driver = hello_driver(100, 10);
    driver.type_char('a');
    driver.type_char('b');
    assert!(
        driver.screen_contains("keys: 2"),
        "counter should read 2 after two keystrokes:\n{}",
        driver.screen()
    );
}

#[test]
fn hello_q_exits() {
    let mut driver = hello_driver(100, 10);
    let reaction = driver.type_char('q');
    assert_eq!(reaction, Reaction::Exit, "'q' should exit");
    assert!(driver.exited());
}

/// Pins the property this file's behavioural assertions above can't: that
/// `examples/hello.rs` teaches the canonical path by never containing
/// hand-computed geometry or a raw `Backend::draw_*` rasteriser call. A
/// future edit could restore `backend.viewport()`/`backend.measure()` and
/// still satisfy every assertion above (the status bar would still land on
/// the last row either way) — this is the only guard that would catch that.
#[test]
fn hello_example_has_no_manual_geometry_or_raw_draw_calls() {
    let src = include_str!("../examples/hello.rs");
    for needle in ["backend.viewport()", "backend.measure("] {
        assert!(
            !src.contains(needle),
            "examples/hello.rs should compute no geometry by hand (found `{needle}`) — \
             use ShellLayout's precomputed fields instead"
        );
    }
    assert!(
        !src.contains("backend.draw_"),
        "examples/hello.rs should paint through ScreenLayout/Surface, not a raw \
         Backend::draw_* call"
    );
}

// ─── TextInputDemo: character typing + editing ──────────────────────────────

#[test]
fn text_input_typing_inserts_text_and_advances_cursor() {
    let mut driver = TuiDriver::new(TextInputDemo::new(), 100, 30);
    for c in "hello".chars() {
        driver.type_char(c);
    }
    assert!(
        driver.screen_contains("hello"),
        "typed text should render:\n{}",
        driver.screen()
    );
    // Status bar reports "line 1 col 6" after 5 chars.
    assert!(
        driver.screen_contains("col 6"),
        "cursor column should advance to 6:\n{}",
        driver.screen()
    );
}

#[test]
fn text_input_backspace_deletes_a_char() {
    let mut driver = TuiDriver::new(TextInputDemo::new(), 100, 30);
    for c in "hi".chars() {
        driver.type_char(c);
    }
    driver.press_named(NamedKey::Backspace);
    assert!(
        driver.screen_contains("col 2"),
        "cursor should move back to col 2 after backspace:\n{}",
        driver.screen()
    );
}

/// Clicking a `TextInput` line moves the cursor there.
#[test]
fn text_input_click_moves_cursor_to_the_clicked_line() {
    let mut driver = TuiDriver::new(TextInputDemo::new(), 100, 30);
    driver.type_char('a');
    driver.type_char('b');
    driver.press_named(NamedKey::Enter);
    driver.type_char('c');
    driver.type_char('d');
    let before = driver.screen();
    assert!(
        before.contains("line 2"),
        "cursor should be on line 2 after typing two lines:\n{before}"
    );

    let (x, y) = driver
        .find("ab")
        .unwrap_or_else(|| panic!("line 'ab' must be visible:\n{before}"));
    driver.click(x, y);

    let after = driver.screen();
    assert!(
        after.contains("line 1"),
        "clicking the first line's row should move the cursor there:\n{after}"
    );
}

// ─── TextInputDemo: selection, delete-over-selection, undo/redo ─────────────
//
// `TextInput` gets real insert/delete/cursor/selection behaviour through
// `apply(EditOp)`, plus undo/redo. These assert against **rendered** screen
// content each time (never the primitive's fields directly) so they catch a
// wiring break between the demo's key handling and what actually reaches
// the screen.

#[test]
fn text_input_shift_left_selects_and_backspace_deletes_the_selection() {
    let mut driver = TuiDriver::new(TextInputDemo::new(), 100, 30);
    for c in "hello".chars() {
        driver.type_char(c);
    }
    assert!(
        driver.screen_contains("hello"),
        "typed text should render:\n{}",
        driver.screen()
    );

    // Shift+Left twice selects the last two characters ("lo").
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    driver.dispatch(UiEvent::KeyPressed {
        key: Key::Named(NamedKey::Left),
        modifiers: shift,
        repeat: false,
    });
    driver.dispatch(UiEvent::KeyPressed {
        key: Key::Named(NamedKey::Left),
        modifiers: shift,
        repeat: false,
    });
    driver.press_named(NamedKey::Backspace);

    let after = driver.screen();
    assert!(
        after.contains("hel") && !after.contains("hello"),
        "backspace over a selection should delete the whole selection, leaving \"hel\":\n{after}"
    );
    assert!(
        after.contains("col 4"),
        "cursor should land right after \"hel\" (col 4):\n{after}"
    );
}

#[test]
fn text_input_ctrl_z_undoes_typed_text_rendered_on_screen() {
    let mut driver = TuiDriver::new(TextInputDemo::new(), 100, 30);
    for c in "hi".chars() {
        driver.type_char(c);
    }
    assert!(
        driver.screen_contains("hi"),
        "typed text should render:\n{}",
        driver.screen()
    );

    driver.ctrl_char('z');

    let after = driver.screen();
    assert!(
        after.contains("col 2"),
        "Ctrl+Z should undo the last keystroke (\"hi\" -> \"h\"), leaving cursor at col 2:\n{after}"
    );
    assert!(
        !after.contains("hi"),
        "the second typed char should no longer be on screen after undo:\n{after}"
    );
}

#[test]
fn text_input_ctrl_shift_z_redoes_after_undo() {
    let mut driver = TuiDriver::new(TextInputDemo::new(), 100, 30);
    for c in "hi".chars() {
        driver.type_char(c);
    }
    driver.ctrl_char('z'); // undo the second char -> "h"
    assert!(
        driver.screen_contains("col 2"),
        "after one undo, cursor should be back at col 2:\n{}",
        driver.screen()
    );

    // Ctrl+Shift+Z (Redo's canonical binding).
    driver.dispatch(UiEvent::KeyPressed {
        key: Key::Char('z'),
        modifiers: Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        },
        repeat: false,
    });

    let after = driver.screen();
    assert!(
        after.contains("hi") && after.contains("col 3"),
        "Ctrl+Shift+Z should redo the undone keystroke, restoring \"hi\":\n{after}"
    );
}

/// The same redo gesture, but starting from the `crossterm::event::KeyEvent`
/// a terminal really delivers rather than a hand-built `UiEvent` — so the
/// `KeyEvent` -> `crossterm_key_to_uievent` -> accelerator -> render path is
/// under test end to end.
///
/// A terminal reports Ctrl+Shift+Z in one of two shapes depending on which
/// keyboard protocol is in play: the resolved glyph `Z` with `SHIFT` already
/// consumed (CSI-u, with the shifted glyph taken from `alternate-key-codes`),
/// or the base key `z` plus a `SHIFT` modifier (legacy decoding). Both must
/// redo, and plain Ctrl+Z must still undo rather than redo.
#[test]
fn text_input_crossterm_ctrl_shift_z_redoes_in_both_reporting_styles() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use quadraui::tui::events::crossterm_key_to_uievent;

    let redo_shapes: &[(char, KeyModifiers)] = &[
        ('Z', KeyModifiers::CONTROL),
        ('z', KeyModifiers::CONTROL | KeyModifiers::SHIFT),
    ];
    for (c, ct_mods) in redo_shapes {
        let mut driver = TuiDriver::new(TextInputDemo::new(), 100, 30);
        for ch in "hi".chars() {
            driver.type_char(ch);
        }

        let undo =
            crossterm_key_to_uievent(KeyEvent::new(KeyCode::Char('z'), KeyModifiers::CONTROL))
                .expect("Ctrl+Z translates to a key press");
        driver.dispatch(undo);
        assert!(
            driver.screen_contains("col 2") && !driver.screen_contains("hi"),
            "Ctrl+Z from a real crossterm event should undo the second char:\n{}",
            driver.screen()
        );

        let redo = crossterm_key_to_uievent(KeyEvent::new(KeyCode::Char(*c), *ct_mods))
            .expect("Ctrl+Shift+Z translates to a key press");
        driver.dispatch(redo);

        let after = driver.screen();
        assert!(
            after.contains("hi") && after.contains("col 3"),
            "Ctrl+Shift+Z reported as Char({c:?}) + {ct_mods:?} should redo, restoring \"hi\":\n\
             {after}"
        );
    }
}

/// A shifted symbol typed on a terminal that negotiated the kitty keyboard
/// protocol still reaches the focused input as the glyph the user typed.
/// The press arrives as the resolved glyph plus the physical `SHIFT` bit;
/// the glyph must be inserted verbatim, not replaced by its unshifted base
/// key and not dropped.
#[test]
fn text_input_crossterm_shifted_symbols_are_typed_verbatim() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use quadraui::tui::events::crossterm_key_to_uievent;

    let mut driver = TuiDriver::new(TextInputDemo::new(), 100, 30);
    for c in ":%?|".chars() {
        let event = crossterm_key_to_uievent(KeyEvent::new(KeyCode::Char(c), KeyModifiers::SHIFT))
            .unwrap_or_else(|| panic!("a {c:?} press translates to a key press"));
        driver.dispatch(event);
    }

    let after = driver.screen();
    assert!(
        after.contains(":%?|"),
        "every shifted symbol should be inserted as typed:\n{after}"
    );
    assert!(
        after.contains("col 5"),
        "four inserted glyphs should leave the cursor at col 5:\n{after}"
    );
}

/// The demo's `handle()` only rejects Ctrl/Cmd held on a `Key::Char` (so
/// Ctrl+<letter> combos don't get typed as literal characters), letting
/// named keys like Home/End reach `EditOp::from_key` with their modifiers
/// intact, making `EditOp::from_key`'s documented Ctrl+Home/Ctrl+End ->
/// MoveDocStart/MoveDocEnd mapping reachable through the demo.
#[test]
fn text_input_ctrl_home_end_move_to_doc_start_and_end() {
    let mut driver = TuiDriver::new(TextInputDemo::new(), 100, 30);
    driver.press_named(NamedKey::Enter); // line 1 -> line 2
    for c in "hi".chars() {
        driver.type_char(c);
    }
    assert!(
        driver.screen_contains("line 2"),
        "cursor should be on line 2 before Ctrl+Home:\n{}",
        driver.screen()
    );

    driver.dispatch(UiEvent::KeyPressed {
        key: Key::Named(NamedKey::Home),
        modifiers: Modifiers {
            ctrl: true,
            ..Modifiers::default()
        },
        repeat: false,
    });
    let after_home = driver.screen();
    assert!(
        after_home.contains("line 1") && after_home.contains("col 1"),
        "Ctrl+Home should move the cursor to the very start of the buffer:\n{after_home}"
    );

    driver.dispatch(UiEvent::KeyPressed {
        key: Key::Named(NamedKey::End),
        modifiers: Modifiers {
            ctrl: true,
            ..Modifiers::default()
        },
        repeat: false,
    });
    let after_end = driver.screen();
    assert!(
        after_end.contains("line 2") && after_end.contains("col 3"),
        "Ctrl+End should move the cursor to the very end of the buffer:\n{after_end}"
    );
}

// ─── DiffViewApp: click routes through DiffViewGeometry::hit_test ───────────

/// Clicking a diff row resolves through `DiffView::layout` +
/// `DiffViewGeometry::hit_test` and is reported in the status bar.
#[test]
fn diff_view_click_on_a_row_reports_it_in_the_status_bar() {
    let mut driver = TuiDriver::new(DiffViewApp::new(), 100, 30);
    let before = driver.screen();
    assert!(
        before.contains("click a row"),
        "status bar should show the hint before any click:\n{before}"
    );

    let (x, y) = driver.find("multiply").unwrap_or_else(|| {
        panic!("'multiply' (a Same row, present on both sides) must be visible:\n{before}")
    });
    driver.click(x, y);

    let after = driver.screen();
    assert!(
        after.contains("clicked row"),
        "clicking a diff row should report it in the status bar:\n{after}"
    );
}

/// A click past the last painted row (below the diff content, still
/// inside the diff-view rect) resolves to `DiffViewHit::Empty` rather
/// than silently matching the nearest row.
#[test]
fn diff_view_click_below_content_is_empty() {
    let mut driver = TuiDriver::new(DiffViewApp::new(), 100, 30);
    // Row 28 is well past this demo's ~9-line diff content but still
    // inside the 29-row diff area (viewport height 30 minus the 1-row
    // status bar).
    driver.click(5.0, 28.0);
    assert!(
        driver.screen_contains("clicked empty area"),
        "clicking past the diff content should report an empty hit:\n{}",
        driver.screen()
    );
}

// ─── ClipboardDemo: native-tool fallback leg ────────────────────────────────

#[test]
fn clipboard_demo_shows_starting_text_and_hint() {
    let driver = TuiDriver::new(ClipboardDemo::new(), 100, 20);
    let screen = driver.screen();
    assert!(
        screen.contains("Copy me to the system clipboard!"),
        "starting line should render:\n{screen}"
    );
    assert!(
        screen.contains("Ctrl-C"),
        "status bar should hint at Ctrl-C:\n{screen}"
    );
}

#[test]
fn clipboard_demo_ctrl_c_writes_through_all_three_legs_and_confirms() {
    // This drives the exact call the fix touches:
    // `TuiClipboard::write_text`, via all three legs (arboard, OSC 52,
    // and the new native-tool fallback on a detached thread). The
    // native tool itself can't be asserted headlessly (no real
    // clipboard exists in CI) — this checks the call completes
    // without panicking/blocking and the app's own confirmation
    // message updates, which is the observable, backend-agnostic
    // contract `write_text` promises its callers.
    let mut driver = TuiDriver::new(ClipboardDemo::new(), 100, 20);
    driver.ctrl_char('c');
    let screen = driver.screen();
    assert!(
        screen.contains("Copied"),
        "Ctrl-C should update the status to confirm the copy:\n{screen}"
    );
}

#[test]
fn clipboard_demo_typing_then_backspace_edits_the_line() {
    let mut driver = TuiDriver::new(ClipboardDemo::new(), 100, 20);
    driver.type_char('!');
    driver.type_char('!');
    driver.press_named(NamedKey::Backspace);
    let screen = driver.screen();
    assert!(
        screen.contains("Copy me to the system clipboard!!"),
        "one '!' should remain appended after a single backspace:\n{screen}"
    );
}

#[test]
fn clipboard_demo_escape_exits() {
    let mut driver = TuiDriver::new(ClipboardDemo::new(), 100, 20);
    assert!(!driver.exited());
    driver.press_named(NamedKey::Escape);
    assert!(driver.exited(), "Escape should exit the demo");
}

// ─── WindowControlDemo: `Backend::window()` / `WindowControl` ──────────────
//
// TUI's `WindowControl` surface has exactly one real capability
// (`set_title`, via OSC 0/2 — see `TuiBackend`'s `impl WindowControl` doc)
// and reports `Unsupported` for everything else, so both outcomes are
// deterministic and assertable headlessly with no live window required.

#[test]
fn window_control_demo_shows_starting_hint() {
    let driver = TuiDriver::new(WindowControlDemo::new(), 100, 20);
    assert!(
        driver.screen_contains("t=title"),
        "status bar should hint at the key bindings:\n{}",
        driver.screen()
    );
}

#[test]
fn window_control_demo_set_title_succeeds_on_tui() {
    let mut driver = TuiDriver::new(WindowControlDemo::new(), 100, 20);
    driver.type_char('t');
    assert!(
        driver.screen_contains("set_title: ok"),
        "TUI genuinely supports set_title (OSC 0/2):\n{}",
        driver.screen()
    );
}

#[test]
fn window_control_demo_fullscreen_reports_unsupported_on_tui() {
    let mut driver = TuiDriver::new(WindowControlDemo::new(), 100, 20);
    driver.type_char('f');
    assert!(
        driver.screen_contains("set_fullscreen: Unsupported"),
        "TUI has no OS window to fullscreen:\n{}",
        driver.screen()
    );
}

#[test]
fn window_control_demo_always_on_top_reports_unsupported_on_tui() {
    let mut driver = TuiDriver::new(WindowControlDemo::new(), 100, 20);
    driver.type_char('a');
    assert!(
        driver.screen_contains("set_always_on_top: Unsupported"),
        "TUI has no OS window to pin on top:\n{}",
        driver.screen()
    );
}

#[test]
fn window_control_demo_escape_exits() {
    let mut driver = TuiDriver::new(WindowControlDemo::new(), 100, 20);
    assert!(!driver.exited());
    driver.press_named(NamedKey::Escape);
    assert!(driver.exited(), "Escape should exit the demo");
}

// ─── PlatformSeamsDemo: `Backend::services()` / `PlatformServices` ─────────
//
// `services()` returns `&dyn PlatformServices` directly (never `None`),
// unlike `WindowControlDemo`'s `window()`, so there's no "no window yet"
// case to fold in. TUI gives an honest real answer for `app_path`,
// reports a host-dependent real `SystemTheme`/`Unsupported` for
// `system_theme`, and reports `Unsupported` for everything else — all
// outcomes are deterministic and assertable headlessly with no live
// desktop required.

#[test]
fn platform_seams_demo_shows_starting_hint() {
    let driver = TuiDriver::new(PlatformSeamsDemo::new(), 100, 20);
    assert!(
        driver.screen_contains("p=path"),
        "status bar should hint at the key bindings:\n{}",
        driver.screen()
    );
}

#[test]
fn platform_seams_demo_app_path_succeeds_on_tui() {
    // `app_path` resolves a per-app user-data directory under the host's
    // home directory, so this asserts the `Ok("...")` shape rather than a
    // specific path — it only needs a resolvable home directory, which
    // holds on every CI runner and dev machine this test runs on.
    let mut driver = TuiDriver::new(PlatformSeamsDemo::new(), 100, 20);
    driver.type_char('p');
    assert!(
        driver.screen_contains("app_path: \""),
        "TUI genuinely supports a per-app user-data path:\n{}",
        driver.screen()
    );
}

#[test]
fn platform_seams_demo_system_theme_surfaces_a_typed_answer_on_tui() {
    let mut driver = TuiDriver::new(PlatformSeamsDemo::new(), 100, 20);
    driver.type_char('t');
    // `system_theme` is host-dependent (`detect_system_theme()` reads the
    // running terminal/desktop), so the value itself isn't pinned here —
    // only that the seam answers with a typed result rather than nothing.
    assert!(
        driver.screen_contains("system_theme: "),
        "TUI should surface a typed SystemTheme/Unsupported answer:\n{}",
        driver.screen()
    );
}

#[test]
fn platform_seams_demo_power_save_block_reports_unsupported_on_tui() {
    let mut driver = TuiDriver::new(PlatformSeamsDemo::new(), 100, 20);
    driver.type_char('w');
    assert!(
        driver.screen_contains("power_save_block: Unsupported"),
        "TUI has no sleep-inhibitor API, so it must not report a blocker it \
         never actually took out:\n{}",
        driver.screen()
    );
}

#[test]
fn platform_seams_demo_login_item_enabled_reports_unsupported_on_tui() {
    let mut driver = TuiDriver::new(PlatformSeamsDemo::new(), 100, 20);
    driver.type_char('e');
    assert!(
        driver.screen_contains("login_item_enabled: Unsupported"),
        "TUI has no login-item registry to query, so it cannot answer \
         whether the app starts at login:\n{}",
        driver.screen()
    );
}

#[test]
fn platform_seams_demo_global_shortcut_reports_unsupported_on_tui() {
    let mut driver = TuiDriver::new(PlatformSeamsDemo::new(), 100, 20);
    driver.type_char('g');
    assert!(
        driver.screen_contains("register_global_shortcut: Unsupported"),
        "TUI has no OS global-shortcut registry:\n{}",
        driver.screen()
    );
}

#[test]
fn platform_seams_demo_drag_out_reports_unsupported_on_tui() {
    let mut driver = TuiDriver::new(PlatformSeamsDemo::new(), 100, 20);
    driver.type_char('d');
    assert!(
        driver.screen_contains("begin_drag_out: Unsupported"),
        "TUI has no OS drag source:\n{}",
        driver.screen()
    );
}

#[test]
fn platform_seams_demo_set_login_item_reports_unsupported_on_tui() {
    let mut driver = TuiDriver::new(PlatformSeamsDemo::new(), 100, 20);
    driver.type_char('l');
    assert!(
        driver.screen_contains("set_login_item: Unsupported"),
        "TUI has no login-item registry to write to:\n{}",
        driver.screen()
    );
}

#[test]
fn platform_seams_demo_default_protocol_client_reports_unsupported_on_tui() {
    let mut driver = TuiDriver::new(PlatformSeamsDemo::new(), 100, 20);
    driver.type_char('o');
    assert!(
        driver.screen_contains("set_as_default_protocol_client: Unsupported"),
        "TUI has no protocol-handler registry:\n{}",
        driver.screen()
    );
}

#[test]
fn platform_seams_demo_add_recent_document_reports_unsupported_on_tui() {
    let mut driver = TuiDriver::new(PlatformSeamsDemo::new(), 100, 20);
    driver.type_char('r');
    assert!(
        driver.screen_contains("add_recent_document: Unsupported"),
        "TUI has no OS recent-documents list:\n{}",
        driver.screen()
    );
}

#[test]
fn platform_seams_demo_clear_recent_documents_reports_unsupported_on_tui() {
    let mut driver = TuiDriver::new(PlatformSeamsDemo::new(), 100, 20);
    driver.type_char('c');
    assert!(
        driver.screen_contains("clear_recent_documents: Unsupported"),
        "TUI has no OS recent-documents list to clear:\n{}",
        driver.screen()
    );
}

#[test]
fn platform_seams_demo_dock_menu_reports_unsupported_on_tui() {
    let mut driver = TuiDriver::new(PlatformSeamsDemo::new(), 100, 20);
    driver.type_char('k');
    assert!(
        driver.screen_contains("set_dock_menu: Unsupported"),
        "TUI has no desktop-shell dock to attach a menu to:\n{}",
        driver.screen()
    );
}

#[test]
fn platform_seams_demo_jump_list_reports_unsupported_on_tui() {
    let mut driver = TuiDriver::new(PlatformSeamsDemo::new(), 100, 20);
    driver.type_char('j');
    assert!(
        driver.screen_contains("set_jump_list: Unsupported"),
        "TUI has no taskbar jump list:\n{}",
        driver.screen()
    );
}

#[test]
fn platform_seams_demo_update_reports_unsupported_on_tui() {
    let mut driver = TuiDriver::new(PlatformSeamsDemo::new(), 100, 20);
    driver.type_char('u');
    assert!(
        driver.screen_contains("download_and_stage: Unsupported"),
        "TUI has no native update mechanism to stage into:\n{}",
        driver.screen()
    );
}

#[test]
fn platform_seams_demo_escape_exits() {
    let mut driver = TuiDriver::new(PlatformSeamsDemo::new(), 100, 20);
    assert!(!driver.exited());
    driver.press_named(NamedKey::Escape);
    assert!(driver.exited(), "Escape should exit the demo");
}

/// `list_handlers`/`choose_handler`/`open_with` are real only on
/// freedesktop.org-Unix, via the `xdg-mime`/`gio` CLIs — see
/// `quadraui::platform::handlers`'s own doc. Stubs both (the same
/// `$PATH`-override technique that crate's own unit tests use) so this
/// end-to-end run through the shipping example is deterministic
/// regardless of what desktop tooling the host running this test
/// actually has installed, rather than asserting a host-dependent
/// `Unsupported`.
#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn platform_seams_demo_list_handlers_choose_handler_and_open_with_delegate_through_a_stub() {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Mutex;

    // Guards every env-var override below against this test file's own
    // other tests running concurrently in the same process — mirrors
    // `quadraui::platform::open_with`'s in-crate `PATH_OVERRIDE_TEST_LOCK`,
    // which this external integration-test binary can't reach directly
    // (it's `pub(crate)`).
    static ENV_LOCK: Mutex<()> = Mutex::new(());
    let _guard = ENV_LOCK.lock().unwrap_or_else(|p| p.into_inner());

    struct RestoreEnv {
        name: &'static str,
        previous: Option<std::ffi::OsString>,
    }
    impl RestoreEnv {
        fn capture(name: &'static str) -> Self {
            Self {
                name,
                previous: std::env::var_os(name),
            }
        }
    }
    impl Drop for RestoreEnv {
        fn drop(&mut self) {
            match self.previous.take() {
                Some(value) => std::env::set_var(self.name, value),
                None => std::env::remove_var(self.name),
            }
        }
    }

    let tmp = tempfile::tempdir().expect("tempdir");
    let apps_dir = tmp.path().join("applications");
    std::fs::create_dir_all(&apps_dir).expect("create applications dir");
    std::fs::write(
        apps_dir.join("stub-editor.desktop"),
        "[Desktop Entry]\nType=Application\nName=Stub Editor\nExec=stub-editor %F\n",
    )
    .expect("write stub desktop entry");

    let bin_dir = tmp.path().join("bin");
    std::fs::create_dir_all(&bin_dir).expect("create bin dir");
    std::fs::write(bin_dir.join("xdg-mime"), "#!/bin/sh\necho text/plain\n")
        .expect("write xdg-mime stub");
    std::fs::write(
        bin_dir.join("gio"),
        "#!/bin/sh\nif [ \"$1\" = \"mime\" ]; then\n  printf 'Default application for \u{2018}%s\u{2019}: stub-editor.desktop\\n' \"$2\"\n  printf 'Registered applications:\\n'\n  printf '\\tstub-editor.desktop\\n'\nfi\nexit 0\n",
    )
    .expect("write gio stub");
    for name in ["xdg-mime", "gio"] {
        std::fs::set_permissions(bin_dir.join(name), std::fs::Permissions::from_mode(0o755))
            .expect("chmod +x stub");
    }

    let _restore_path = RestoreEnv::capture("PATH");
    std::env::set_var("PATH", &bin_dir);
    let _restore_data_dirs = RestoreEnv::capture("XDG_DATA_DIRS");
    std::env::set_var("XDG_DATA_DIRS", tmp.path());

    // Wide enough that the status bar's priority-drop layout never has to
    // truncate the full `{:?}`-formatted `ServiceResult<HandlerApp>` text
    // this test asserts against in full.
    let mut driver = TuiDriver::new(PlatformSeamsDemo::new(), 220, 20);

    driver.type_char('h');
    assert!(
        driver.screen_contains("list_handlers: [HandlerApp"),
        "the stubbed xdg-mime/gio tools must answer a real handler list:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("Stub Editor"),
        "the listed handler's name must come from the stubbed .desktop file:\n{}",
        driver.screen()
    );

    driver.queue_dialog_events(vec![UiEvent::KeyPressed {
        key: Key::Named(NamedKey::Enter),
        modifiers: Modifiers::default(),
        repeat: false,
    }]);
    driver.type_char('H');
    assert!(
        driver.screen_contains("choose_handler: Some(HandlerApp"),
        "Enter must confirm the one (default) handler the stub offers:\n{}",
        driver.screen()
    );

    driver.type_char('W');
    assert!(
        driver.screen_contains("open_with: ()"),
        "open_with must delegate to the stubbed `gio launch`:\n{}",
        driver.screen()
    );
}

// ─── CaretShapeDemo: `Backend::set_caret_shape` ────────────────────────────
//
// The DECSCUSR write itself lands on real `std::io::stdout()`, so there is
// nothing in `TestBackend`'s frame buffer to assert the escape sequence
// against (same shape as `WindowControlDemo`'s un-assertable window-state
// changes). What's driver-testable is the call being *issued* once per
// mode change — the status bar's call counter proves that without needing
// to observe the bytes.

#[test]
fn caret_shape_demo_shows_starting_hint() {
    let driver = TuiDriver::new(CaretShapeDemo::new(), 100, 20);
    assert!(
        driver.screen_contains("i=insert r=replace n=normal"),
        "status bar should hint at the key bindings:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("mode: Normal"),
        "demo should start in Normal (Block) mode:\n{}",
        driver.screen()
    );
}

#[test]
fn caret_shape_demo_i_switches_to_insert_and_calls_set_caret_shape() {
    let mut driver = TuiDriver::new(CaretShapeDemo::new(), 100, 20);
    driver.type_char('i');
    let screen = driver.screen();
    assert!(
        screen.contains("mode: Insert"),
        "'i' should switch to Insert mode:\n{screen}"
    );
    assert!(
        screen.contains("set_caret_shape calls: 1"),
        "switching mode should call Backend::set_caret_shape exactly once:\n{screen}"
    );
}

#[test]
fn caret_shape_demo_r_switches_to_replace_pending() {
    let mut driver = TuiDriver::new(CaretShapeDemo::new(), 100, 20);
    driver.type_char('r');
    let screen = driver.screen();
    assert!(
        screen.contains("mode: Replace-pending"),
        "'r' should switch to Replace-pending (Underline) mode:\n{screen}"
    );
    assert!(
        screen.contains("set_caret_shape calls: 1"),
        "switching mode should call Backend::set_caret_shape exactly once:\n{screen}"
    );
}

#[test]
fn caret_shape_demo_repeated_key_does_not_call_set_caret_shape_again() {
    let mut driver = TuiDriver::new(CaretShapeDemo::new(), 100, 20);
    driver.type_char('i');
    driver.type_char('i');
    let screen = driver.screen();
    assert!(
        screen.contains("set_caret_shape calls: 1"),
        "re-pressing 'i' while already in Insert mode should not re-issue \
         the terminal write:\n{screen}"
    );
}

#[test]
fn caret_shape_demo_escape_exits() {
    let mut driver = TuiDriver::new(CaretShapeDemo::new(), 100, 20);
    assert!(!driver.exited());
    driver.press_named(NamedKey::Escape);
    assert!(driver.exited(), "Escape should exit the demo");
}

// ─── FileDialogDemo: TUI open/save/folder all return a real path ───────────
//
// `show_file_open_dialog` / `show_file_save_dialog` / `show_folder_open_dialog`
// each drive a real `compose::FilePicker` /
// `compose::FolderPicker` through a nested draw-and-read loop and
// resolve to whichever path the (scripted, via
// `TuiDriver::queue_dialog_events`) input actually picked. These tests
// pin that positive contract. The GTK path (a real, modal,
// nested-mainloop-pumped `gtk4::FileDialog`) can't be driven by
// `TuiDriver` — it's covered by the `gtk_file_dialog` example's manual
// smoke test instead.

#[test]
fn file_dialog_demo_shows_starting_hint() {
    let driver = TuiDriver::new(FileDialogDemo::new(), 100, 20);
    let screen = driver.screen();
    assert!(
        screen.contains("o = open"),
        "status bar should hint at the open/save keys:\n{screen}"
    );
    assert!(
        screen.contains("f = folder"),
        "status bar should hint at the folder key (quadraui#935):\n{screen}"
    );
}

/// Uses the plain `FileDialogDemo::new()` (no
/// `FileDialogDemo::with_initial_dir` override), so `show_file_open_dialog`
/// roots at `std::env::current_dir()` — this test's own process cwd, which
/// `cargo test` sets to the package root (`quadraui/`, this crate's own
/// `CARGO_MANIFEST_DIR`) for every integration-test binary. `build.rs`
/// lives there and always matches the demo's `*.rs` filter, so typing
/// "build" then Enter is a stable, layout-independent way to confirm a
/// real file — no tempdir plumbing needed.
#[test]
fn file_dialog_demo_open_confirms_a_real_path_on_tui() {
    let mut driver = TuiDriver::new(FileDialogDemo::new(), 100, 20);
    driver.queue_dialog_events(vec![
        UiEvent::KeyPressed {
            key: Key::Char('b'),
            modifiers: Modifiers::default(),
            repeat: false,
        },
        UiEvent::KeyPressed {
            key: Key::Char('u'),
            modifiers: Modifiers::default(),
            repeat: false,
        },
        UiEvent::KeyPressed {
            key: Key::Char('i'),
            modifiers: Modifiers::default(),
            repeat: false,
        },
        UiEvent::KeyPressed {
            key: Key::Char('l'),
            modifiers: Modifiers::default(),
            repeat: false,
        },
        UiEvent::KeyPressed {
            key: Key::Char('d'),
            modifiers: Modifiers::default(),
            repeat: false,
        },
        UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Enter),
            modifiers: Modifiers::default(),
            repeat: false,
        },
    ]);
    driver.type_char('o');
    let screen = driver.screen();
    assert!(
        screen.contains("Opened:") && screen.contains("build.rs"),
        "typing a filter that narrows to build.rs then Enter must confirm that real path:\n{screen}"
    );
}

/// With no scripted input, the nested loop's very first event synthesizes
/// Escape to cancel the picker — proves cancellation still reaches the app
/// as `None`, distinct from unsupported (TUI genuinely has a working picker
/// now; `None` here means "the user backed out").
#[test]
fn file_dialog_demo_open_cancelled_returns_none_on_tui() {
    let mut driver = TuiDriver::new(FileDialogDemo::new(), 100, 20);
    driver.type_char('o');
    let screen = driver.screen();
    assert!(
        screen.contains("Open cancelled"),
        "an un-driven open dialog must cancel (None), not hang or silently confirm:\n{screen}"
    );
}

/// `FileDialogDemo`'s `s` handler seeds `initial_filename: "untitled.txt"` —
/// confirming with an immediate Enter (no typing, no navigation) must save
/// under that seeded name verbatim. The picker's ".." row defaults to
/// selected, so Enter used to act on it instead of the seeded filename.
#[test]
fn file_dialog_demo_save_confirms_the_seeded_filename_on_tui() {
    let mut driver = TuiDriver::new(FileDialogDemo::new(), 100, 20);
    driver.queue_dialog_events(vec![UiEvent::KeyPressed {
        key: Key::Named(NamedKey::Enter),
        modifiers: Modifiers::default(),
        repeat: false,
    }]);
    driver.type_char('s');
    let screen = driver.screen();
    assert!(
        screen.contains("Save as:") && screen.contains("untitled.txt"),
        "immediate Enter must save under the seeded filename, not navigate or cancel:\n{screen}"
    );
}

/// Both tests above confirm a path rooted at `std::env::current_dir()`, and
/// `FileDialogDemo` used to paint the whole absolute path as a right-hand
/// `StatusBarSegment`. The right group is right-aligned and painted after
/// the left segments, so once the path grew past the 100-column test
/// terminal its tail — the `build.rs` / `untitled.txt` those tests assert
/// on — was clipped off the screen. The long message lives in a left
/// segment (clipping harmlessly from its tail) and only the path's leaf
/// goes in the short right segment, so the regression can't hide again on
/// a short path.
#[test]
fn file_dialog_demo_confirmed_status_survives_a_path_longer_than_the_screen() {
    // 140-char directory name ⇒ an absolute path comfortably wider than
    // the 100-column screen below, whatever tempdir's base is.
    let long_name = "q".repeat(140);
    let tmp = tempfile::Builder::new()
        .prefix(&long_name)
        .tempdir()
        .expect("create temp dir");
    std::fs::write(tmp.path().join("deepfile.rs"), b"").expect("write file");
    assert!(
        tmp.path().join("deepfile.rs").display().to_string().len() > 100,
        "the temp root must be wider than the screen for this test to mean anything"
    );

    // ── Open leg ──────────────────────────────────────────────────────
    let mut open_driver = TuiDriver::new(FileDialogDemo::with_initial_dir(tmp.path()), 100, 20);
    let mut script: Vec<UiEvent> = "deepfile"
        .chars()
        .map(|c| UiEvent::KeyPressed {
            key: Key::Char(c),
            modifiers: Modifiers::default(),
            repeat: false,
        })
        .collect();
    script.push(UiEvent::KeyPressed {
        key: Key::Named(NamedKey::Enter),
        modifiers: Modifiers::default(),
        repeat: false,
    });
    open_driver.queue_dialog_events(script);
    open_driver.type_char('o');
    let screen = open_driver.screen();
    assert!(
        screen.contains("Opened:"),
        "the confirmed-path message must stay visible even when the path \
         is longer than the bar is wide:\n{screen}"
    );
    assert!(
        screen.contains("✓ deepfile.rs"),
        "the right segment should show the confirmed file's leaf name:\n{screen}"
    );

    // ── Save leg ──────────────────────────────────────────────────────
    let mut save_driver = TuiDriver::new(FileDialogDemo::with_initial_dir(tmp.path()), 100, 20);
    save_driver.queue_dialog_events(vec![UiEvent::KeyPressed {
        key: Key::Named(NamedKey::Enter),
        modifiers: Modifiers::default(),
        repeat: false,
    }]);
    save_driver.type_char('s');
    let screen = save_driver.screen();
    assert!(
        screen.contains("Save as:"),
        "the save message must stay visible on an over-long path:\n{screen}"
    );
    assert!(
        screen.contains("✓ untitled.txt"),
        "the right segment should show the seeded filename:\n{screen}"
    );
}

/// Roots the demo at a tempdir this test controls (via
/// `FileDialogDemo::with_initial_dir`, which feeds every dialog's
/// `FileDialogOptions::initial_dir` through `base_opts`) rather than
/// `std::env::current_dir()`, so the assertion below pins the exact leaf
/// confirmed instead of a substring any checkout path might satisfy
/// vacuously.
#[test]
fn file_dialog_demo_folder_confirms_a_real_path_on_tui() {
    let tmp = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir(tmp.path().join("targetdir")).expect("create dir");
    let mut driver = TuiDriver::new(FileDialogDemo::with_initial_dir(tmp.path()), 100, 20);
    driver.queue_dialog_events(vec![
        UiEvent::KeyPressed {
            key: Key::Char('t'),
            modifiers: Modifiers::default(),
            repeat: false,
        },
        UiEvent::KeyPressed {
            key: Key::Char('a'),
            modifiers: Modifiers::default(),
            repeat: false,
        },
        UiEvent::KeyPressed {
            key: Key::Char('r'),
            modifiers: Modifiers::default(),
            repeat: false,
        },
        UiEvent::KeyPressed {
            key: Key::Char('g'),
            modifiers: Modifiers::default(),
            repeat: false,
        },
        UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Enter),
            modifiers: Modifiers::default(),
            repeat: false,
        },
    ]);
    driver.type_char('f');
    let screen = driver.screen();
    assert!(
        screen.contains("Folder:") && screen.contains("✓ targetdir"),
        "typing a filter that narrows to targetdir then Enter must confirm that real folder path:\n{screen}"
    );
}

/// With no scripted input, the nested loop's very first event synthesizes
/// Escape to cancel the picker — proves cancellation still reaches the app
/// as `None`, distinct from unsupported (TUI genuinely has a working
/// folder picker now; `None` here means "the user backed out").
#[test]
fn file_dialog_demo_folder_cancelled_returns_none_on_tui() {
    let mut driver = TuiDriver::new(FileDialogDemo::new(), 100, 20);
    driver.type_char('f');
    let screen = driver.screen();
    assert!(
        screen.contains("Folder pick cancelled"),
        "an un-driven folder dialog must cancel (None), not hang or silently confirm:\n{screen}"
    );
}

/// `m` drives `show_file_open_dialog_multi` with `FilePicker`'s
/// multi-select on: `Tab` marks the highlighted row without closing the
/// picker, and `Enter` resolves to every marked row — not just the one
/// Enter lands on.
#[test]
fn file_dialog_demo_multi_confirms_every_marked_path_on_tui() {
    let tmp = tempfile::tempdir().expect("tempdir");
    std::fs::write(tmp.path().join("alpha.rs"), b"").expect("write alpha");
    std::fs::write(tmp.path().join("beta.rs"), b"").expect("write beta");
    let mut driver = TuiDriver::new(FileDialogDemo::with_initial_dir(tmp.path()), 100, 20);
    let key = |key| UiEvent::KeyPressed {
        key,
        modifiers: Modifiers::default(),
        repeat: false,
    };
    driver.queue_dialog_events(vec![
        // Rows are "..", "alpha.rs", "beta.rs" — move onto "alpha.rs" and
        // mark it, then "beta.rs" and mark that too, then confirm.
        key(Key::Named(NamedKey::Down)),
        key(Key::Named(NamedKey::Tab)),
        key(Key::Named(NamedKey::Down)),
        key(Key::Named(NamedKey::Tab)),
        key(Key::Named(NamedKey::Enter)),
    ]);
    driver.type_char('m');
    let screen = driver.screen();
    assert!(
        screen.contains("Opened 2 file(s): alpha.rs, beta.rs"),
        "Tab-marking two rows then Enter must confirm both, not just the \
         highlighted one:\n{screen}"
    );
}

/// With nothing marked, `m` still resolves to the single highlighted
/// row — a user who never touches `Tab` sees the same single-file
/// behavior `o` gives them.
#[test]
fn file_dialog_demo_multi_falls_back_to_single_path_without_marks_on_tui() {
    let tmp = tempfile::tempdir().expect("tempdir");
    std::fs::write(tmp.path().join("target.rs"), b"").expect("write file");
    let mut driver = TuiDriver::new(FileDialogDemo::with_initial_dir(tmp.path()), 100, 20);
    driver.queue_dialog_events(vec![UiEvent::KeyPressed {
        key: Key::Named(NamedKey::Down),
        modifiers: Modifiers::default(),
        repeat: false,
    }]);
    driver.queue_dialog_events(vec![UiEvent::KeyPressed {
        key: Key::Named(NamedKey::Enter),
        modifiers: Modifiers::default(),
        repeat: false,
    }]);
    driver.type_char('m');
    let screen = driver.screen();
    assert!(
        screen.contains("Opened 1 file(s)") && screen.contains("target.rs"),
        "no marks means the single highlighted row is still confirmed:\n{screen}"
    );
}

/// With no scripted input, the nested loop's first event synthesizes
/// Escape — the multi-select dialog cancels to `None` exactly like the
/// single-select one.
#[test]
fn file_dialog_demo_multi_cancelled_returns_none_on_tui() {
    let mut driver = TuiDriver::new(FileDialogDemo::new(), 100, 20);
    driver.type_char('m');
    let screen = driver.screen();
    assert!(
        screen.contains("Open (multi) cancelled"),
        "an un-driven multi-open dialog must cancel (None):\n{screen}"
    );
}

#[test]
fn file_dialog_demo_escape_exits() {
    let mut driver = TuiDriver::new(FileDialogDemo::new(), 100, 20);
    assert!(!driver.exited());
    driver.press_named(NamedKey::Escape);
    assert!(driver.exited(), "Escape should exit the demo");
}

// ─── MessageDialogDemo: TUI now returns a real button choice ───────────────
//
// `show_message_dialog` drives a real `compose::MessageDialog`
// through a nested draw-and-read loop and resolves to whichever button the
// (scripted, via `TuiDriver::queue_dialog_events`) input actually chose.
// These tests pin that positive contract — a real button id reaches the
// app, not `None` — so a future change can't silently regress TUI. The GTK
// path (a real, modal, nested-mainloop-pumped `gtk4::AlertDialog`) still
// can't be driven by `TuiDriver` — it's covered by the `gtk_message_dialog`
// example's manual smoke test instead.

#[test]
fn message_dialog_demo_shows_starting_hint() {
    let driver = TuiDriver::new(MessageDialogDemo::new(), 100, 20);
    let screen = driver.screen();
    assert!(
        screen.contains("m = show dialog"),
        "status bar should hint at the dialog key:\n{screen}"
    );
}

/// Scripting `Right` (move focus off the default "Keep Editing" button)
/// then `Enter` must resolve to the *other* button ("Discard") — proof
/// the nested loop's button-focus state machine, not just its
/// Escape/default fallback, reaches the app for real on TUI.
#[test]
fn message_dialog_demo_resolves_a_real_non_default_button_on_tui() {
    let mut driver = TuiDriver::new(MessageDialogDemo::new(), 100, 20);
    driver.queue_dialog_events(vec![
        UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Right),
            modifiers: Modifiers::default(),
            repeat: false,
        },
        UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Enter),
            modifiers: Modifiers::default(),
            repeat: false,
        },
    ]);
    driver.type_char('m');
    let screen = driver.screen();
    assert!(
        screen.contains("Discarded"),
        "moving focus to the second button and confirming must resolve it, not the default:\n{screen}"
    );
}

/// The nested loop's own dialog-open call still resolves — via the same
/// Escape-synthesis — to the cancel/default button ("Keep Editing" is
/// both here), not `None`. Even an un-driven TUI dialog call returns a real
/// choice.
#[test]
fn message_dialog_demo_resolves_default_button_with_no_scripted_input() {
    let mut driver = TuiDriver::new(MessageDialogDemo::new(), 100, 20);
    driver.type_char('m');
    let screen = driver.screen();
    assert!(
        screen.contains("Kept editing"),
        "un-driven dialog must still resolve to a real button, not None:\n{screen}"
    );
}

#[test]
fn message_dialog_demo_escape_exits() {
    let mut driver = TuiDriver::new(MessageDialogDemo::new(), 100, 20);
    assert!(!driver.exited());
    driver.press_named(NamedKey::Escape);
    assert!(driver.exited(), "Escape should exit the demo");
}

// ─── MessageListApp: click routes through MessageList::hit_test ─────────────

/// Clicking a message row resolves through `MessageList::hit_test` and is
/// reported in the status bar.
#[test]
fn message_list_click_on_a_row_reports_it_in_the_status_bar() {
    let mut driver = TuiDriver::new(MessageListApp::new(), 100, 30);
    let before = driver.screen();
    assert!(
        before.contains("click a row"),
        "status bar should show the hint before any click:\n{before}"
    );

    let (x, y) = driver
        .find("row 0:")
        .unwrap_or_else(|| panic!("'row 0:' must be visible on startup:\n{before}"));
    driver.click(x, y);

    let after = driver.screen();
    assert!(
        after.contains("clicked row 0"),
        "clicking the first row should report row 0 in the status bar:\n{after}"
    );
}

/// Scrolling with `j` shifts which row a given screen position resolves
/// to — proving the click routes through `scroll_top`, not a fixed
/// index.
#[test]
fn message_list_click_after_scrolling_resolves_the_shifted_row() {
    let mut driver = TuiDriver::new(MessageListApp::new(), 100, 30);
    for _ in 0..3 {
        driver.type_char('j');
    }
    let (x, y) = driver
        .find("row 3:")
        .unwrap_or_else(|| panic!("'row 3:' should now be the top row after scrolling"));
    driver.click(x, y);

    assert!(
        driver.screen_contains("clicked row 3"),
        "after scrolling by 3, the top row's click should resolve to row 3:\n{}",
        driver.screen()
    );
}

#[test]
fn message_list_demo_q_exits() {
    let mut driver = TuiDriver::new(MessageListApp::new(), 100, 30);
    driver.type_char('q');
    assert!(driver.exited(), "'q' should exit the message list demo");
}

// ─── FindReplaceApp: clicks route through the panel's frame-tree widget ─

/// Clicking a toggle button resolves through the panel's own
/// `Interactive::handle` and the flipped switch is reported in the status
/// bar.
#[test]
fn find_replace_click_on_toggle_case_reports_it() {
    let mut driver = TuiDriver::new(FindReplaceApp::new(), 100, 20);
    let before = driver.screen();
    assert!(
        before.contains("click a button"),
        "status bar should show the hint before any click:\n{before}"
    );

    let (x, y) = driver
        .find("Aa")
        .unwrap_or_else(|| panic!("the 'Aa' case-toggle glyph must be visible:\n{before}"));
    driver.click(x, y);

    let after = driver.screen();
    assert!(
        after.contains("CaseSensitive on"),
        "clicking the 'Aa' glyph should report CaseSensitive on in the status bar:\n{after}"
    );
}

/// The chevron click toggles the replace row on — a second row of
/// buttons (preserve-case, replace-current, replace-all) becomes
/// visible, proving `hit_regions` were rebuilt after the state change.
#[test]
fn find_replace_click_chevron_reveals_replace_row() {
    let mut driver = TuiDriver::new(FindReplaceApp::new(), 100, 20);
    let before = driver.screen();
    assert!(
        !before.contains("R1"),
        "replace row should be hidden initially:\n{before}"
    );

    let (x, y) = driver
        .find("\u{25b6}")
        .unwrap_or_else(|| panic!("the closed-state chevron must be visible:\n{before}"));
    driver.click(x, y);

    let after = driver.screen();
    assert!(
        after.contains("ShowReplace on"),
        "clicking the chevron should report it in the status bar:\n{after}"
    );
    assert!(
        after.contains("R1"),
        "the replace row's 'R1' glyph should now be visible:\n{after}"
    );
}

/// The panel's layout projects its cell regions at one cell per unit on
/// TUI. The find row's "ab" (whole-word) and ".*" (regex) toggles are
/// exercised end to end here: located via `driver.find`, clicked, and
/// confirmed via the status bar.
#[test]
fn find_replace_click_on_toggle_whole_word_and_regex_report_them() {
    let mut driver = TuiDriver::new(FindReplaceApp::new(), 100, 20);

    let (x, y) = driver.find("ab").unwrap_or_else(|| {
        panic!(
            "the 'ab' whole-word glyph must be visible:\n{}",
            driver.screen()
        )
    });
    driver.click(x, y);
    assert!(
        driver.screen_contains("WholeWord on"),
        "clicking the 'ab' glyph should report WholeWord on in the status bar:\n{}",
        driver.screen()
    );

    let (x, y) = driver
        .find(".*")
        .unwrap_or_else(|| panic!("the '.*' regex glyph must be visible:\n{}", driver.screen()));
    driver.click(x, y);
    assert!(
        driver.screen_contains("Regex on"),
        "clicking the '.*' glyph should report Regex on in the status bar:\n{}",
        driver.screen()
    );
}

/// The replace row's toggle ("AB", preserve-case) lives at `row = 1` in
/// `hit_regions` — unlike the find-row toggles above, which all sit at
/// `row = 0`. Revealing it via `r` (rather than clicking the chevron,
/// already covered above) and clicking it end to end exercises the
/// layout's projection of a non-zero `region.row`.
#[test]
fn find_replace_click_on_replace_row_toggle_preserve_case_reports_it() {
    let mut driver = TuiDriver::new(FindReplaceApp::new(), 100, 20);
    driver.type_char('r');
    assert!(
        driver.screen_contains("AB"),
        "the replace row's 'AB' preserve-case glyph should be visible after 'r':\n{}",
        driver.screen()
    );

    let (x, y) = driver.find("AB").unwrap_or_else(|| {
        panic!(
            "the 'AB' preserve-case glyph must be visible:\n{}",
            driver.screen()
        )
    });
    driver.click(x, y);

    assert!(
        driver.screen_contains("PreserveCase on"),
        "clicking the 'AB' glyph on the replace row should report PreserveCase on \
         in the status bar:\n{}",
        driver.screen()
    );
}

#[test]
fn find_replace_demo_q_exits() {
    let mut driver = TuiDriver::new(FindReplaceApp::new(), 100, 20);
    driver.type_char('q');
    assert!(driver.exited(), "'q' should exit the find/replace demo");
}

// ─── AppState (demo): tab switching ─────────────────────────────────────────

#[test]
fn demo_arrow_keys_switch_active_tab() {
    let mut driver = TuiDriver::new(AppState::new(), 160, 40);
    assert!(
        driver.screen_contains("Tab 1"),
        "initial active tab indicator:\n{}",
        driver.screen()
    );
    driver.press_named(NamedKey::Right);
    assert!(
        driver.screen_contains("Tab 2"),
        "Right arrow should advance to Tab 2:\n{}",
        driver.screen()
    );
}

#[test]
fn demo_n_opens_a_new_scratch_tab() {
    let mut driver = TuiDriver::new(AppState::new(), 160, 40);
    driver.type_char('n');
    assert!(
        driver.screen_contains("scratch"),
        "'n' should open a new scratch tab:\n{}",
        driver.screen()
    );
}

// ─── SelectionDemo (shell-runner path): drag + Ctrl-C via run_with_shell ───────
//
// `SelectionDemo` implements `ShellApp` (not `AppLogic` directly) and is
// driven by `run_with_shell` in production. Here we use `driver_with_shell`
// to construct the same `ShellAdapter` wrapper that `run_with_shell` builds,
// then script events through it — exercising the full
// `ShellApp → ShellAdapter::render() → register_text_region()` call chain
// that the `AppLogic`-only tests cannot reach.

/// Full `run_with_shell` path: drag to select, then Ctrl-C copies the text
/// and `SelectionDemo` echoes it in the status bar as `Copied: "..."`.
///
/// This test proves that `ShellAdapter::render()` correctly threads the backend
/// into `app.render_content()` so `register_text_region()` is called, making
/// the selection pipeline operational for `run_with_shell` consumers.
#[test]
fn shell_runner_path_drag_and_ctrl_c_copies_text() {
    let config = SelectionDemo::config();
    let mut driver = driver_with_shell(SelectionDemo::new(), config, 80, 24);

    // Locate a word from the first content line so we have real coordinates.
    let (x0, y0) = driver
        .find("quick")
        .unwrap_or_else(|| panic!("content not rendered via shell path:\n{}", driver.screen()));

    // Drag to a word on a lower line.
    let (x1, y1) = driver
        .find("wizards")
        .unwrap_or_else(|| panic!("second content line not rendered:\n{}", driver.screen()));

    driver.mouse_down(x0, y0);
    driver.mouse_move(x1, y1);
    assert!(
        driver.screen_contains("Selecting"),
        "drag in shell-runner path should show selection feedback:\n{}",
        driver.screen()
    );
    driver.mouse_up(x1, y1);

    // Ctrl-C must copy the selection and SelectionDemo should display the
    // "Copied:" banner — proving the TextCopied event reached the ShellApp.
    driver.ctrl_char('c');
    let screen = driver.screen();
    assert!(
        screen.contains("Copied:"),
        "Ctrl-C via run_with_shell path must copy the selection:\n{screen}"
    );
    assert!(
        screen.contains("quick") || screen.contains("brown"),
        "copied preview should contain selected text:\n{screen}"
    );
}

// ─── AppShellDemo: ShellApp activity-bar keyboard focus hook ────────────────
//
// `AppShellDemo` implements `ShellApp` and binds `Tab` to
// `ShellContext::request_activity_keyboard_focus()`. j/k navigation, Enter
// activation, Escape cancellation are driven by `ShellAdapter::handle`
// itself, intercepting the synthesized `UiEvent::ActivityBar` before it
// would reach `AppShellDemo::handle`. These tests prove the full
// `Tab → focus → j/k → Enter` round trip works for a `ShellApp` consumer.
//
// `Reaction::Redraw` vs `Reaction::Continue` is the key signal: j/k/
// Escape have no meaning to `AppShellDemo::handle` on their own (it would
// return `Continue` for an unmatched raw key), so a `Redraw` after pressing
// them proves `ShellAdapter` actually intercepted and handled the
// synthesized `ActivityBar` event.

/// `Tab` focuses the activity bar, `j` `j` moves the keyboard cursor down
/// two items (explorer → search → git), and `Enter` activates the
/// selection — switching to the Source Control panel and notifying
/// `AppShellDemo::on_shell_event_ctx`, which is what paints "Panel: panel:git".
#[test]
fn appshell_demo_tab_focus_then_jj_enter_switches_panel() {
    let config = AppShellDemo::config();
    let mut driver = driver_with_shell(AppShellDemo::new(), config, 80, 24);

    assert!(
        driver.screen_contains("Tab=focus bar"),
        "initial hint should mention the Tab trigger:\n{}",
        driver.screen()
    );

    let reaction = driver.press_named(NamedKey::Tab);
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "Tab should request activity-bar keyboard focus and redraw"
    );
    assert!(
        driver.screen_contains("Activity bar focused"),
        "focusing the bar should update the status hint:\n{}",
        driver.screen()
    );

    // Cursor starts at index 0 (explorer). Two `j` presses move it to
    // index 2 (git) — 3 top panels, cursor saturates instead of wrapping.
    for _ in 0..2 {
        let reaction = driver.type_char('j');
        assert_eq!(
            reaction,
            Reaction::Redraw,
            "'j' while focused must be intercepted as ActivityBar nav, not fall through:\n{}",
            driver.screen()
        );
    }

    let reaction = driver.press_named(NamedKey::Enter);
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "Enter should activate the selected item and redraw"
    );
    assert!(
        driver.screen_contains("Panel: panel:git"),
        "activating the cursor item should switch to the git panel and notify on_shell_event_ctx:\n{}",
        driver.screen()
    );
}

/// `Escape` while the bar is focused cancels keyboard-cursor mode without
/// switching panels — and, crucially, releases focus so a *subsequent* key
/// (here `q`) reaches `AppShellDemo::handle` again instead of being
/// swallowed as activity-bar navigation.
#[test]
fn appshell_demo_escape_cancels_focus_without_switching_panel() {
    let config = AppShellDemo::config();
    let mut driver = driver_with_shell(AppShellDemo::new(), config, 80, 24);

    driver.press_named(NamedKey::Tab);
    assert!(driver.screen_contains("Activity bar focused"));

    let reaction = driver.press_named(NamedKey::Escape);
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "Escape while focused should cancel, not exit the app"
    );
    assert!(
        !driver.exited(),
        "Escape while focused must not quit the demo"
    );
    assert!(
        !driver.screen_contains("Panel:"),
        "cancelling must not have activated any panel switch:\n{}",
        driver.screen()
    );

    // If focus had not actually been released, 'q' would still be routed
    // as an (unbound) ActivityBar key and return Continue. Getting Exit
    // proves 'q' reached `AppShellDemo::handle`'s raw KeyPressed match arm.
    let reaction = driver.type_char('q');
    assert_eq!(
        reaction,
        Reaction::Exit,
        "'q' after Escape should quit via the app's own binding, proving focus was released"
    );
}

/// An app can queue a panel switch from inside its own `handle()` via
/// `ShellApp::take_requested_panel` — no ActivityBar click, no keyboard-cursor
/// mode — and `ShellAdapter` must apply it to the *real* `ShellView` state
/// (sidebar header) and re-notify `on_shell_event_ctx`, not just let the
/// app's own internal view state drift out of sync with the chrome.
#[test]
fn appshell_demo_programmatic_panel_switch_updates_chrome() {
    let config = AppShellDemo::config();
    let mut driver = driver_with_shell(AppShellDemo::new(), config, 100, 30);

    assert!(
        driver.screen_contains("EXPLORER"),
        "starts on the default (index 0) Explorer panel:\n{}",
        driver.screen()
    );

    let reaction = driver.type_char('p');
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "queuing + applying a requested panel switch must redraw"
    );

    assert!(
        driver.screen_contains("SOURCE CONTROL"),
        "sidebar header must follow the programmatic switch to panel:git, \
         not stay stuck on the previously-active panel:\n{}",
        driver.screen()
    );
    assert!(
        !driver.screen_contains("EXPLORER"),
        "the stale Explorer header must not still be showing:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("Panel: panel:git"),
        "on_shell_event_ctx(PanelChanged) must fire for a programmatic switch \
         exactly as it does for a mouse-driven one:\n{}",
        driver.screen()
    );
}

/// A bottom item (the Settings gear, added via `with_bottom_items`) can own
/// the sidebar header once its `BottomItemClicked` handler calls
/// `show_panel` — `show_panel` now works for a bottom item's id, so the
/// header gets captioned with the actual panel the sidebar shows.
#[test]
fn appshell_demo_bottom_item_show_panel_retitles_sidebar_header() {
    let config = AppShellDemo::config();
    let mut driver = driver_with_shell(AppShellDemo::new(), config, 80, 24);

    assert!(
        driver.screen_contains("EXPLORER"),
        "starts on the default (index 0) Explorer panel:\n{}",
        driver.screen()
    );

    // Tab focuses the activity bar; three `j`s move the keyboard cursor
    // from Explorer (index 0) past Search/Git (1, 2) to the Settings
    // bottom item (combined index 3 — the first item past the 3 top
    // panels), the same cursor arithmetic
    // `appshell_demo_tab_focus_then_jj_enter_switches_panel` uses for git.
    driver.press_named(NamedKey::Tab);
    for _ in 0..3 {
        let reaction = driver.type_char('j');
        assert_eq!(
            reaction,
            Reaction::Redraw,
            "'j' while focused must be intercepted as ActivityBar nav:\n{}",
            driver.screen()
        );
    }
    let reaction = driver.press_named(NamedKey::Enter);
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "activating the Settings bottom item must redraw"
    );

    assert!(
        driver.screen_contains("Settings"),
        "the sidebar header must retitle to the bottom item that now owns it:\n{}",
        driver.screen()
    );
    assert!(
        !driver.screen_contains("EXPLORER"),
        "the stale Explorer header must not still be showing once Settings \
         owns the sidebar:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("Bottom: panel:settings"),
        "on_shell_event_ctx(BottomItemClicked) must still fire as before:\n{}",
        driver.screen()
    );

    // Now click a *different* top panel through
    // the real mouse click path (not `show_panel` directly) and confirm
    // the header reclaims from Settings. Before the fix,
    // `handle_activity_click`'s top-panel arm never cleared
    // `sidebar_bottom_owner`, so the header stayed stuck on "Settings"
    // forever after this point.
    let (x, y) = driver.find("G │").unwrap_or_else(|| {
        panic!(
            "Source Control's activity-bar row (icon + separator) should be painted:\n{}",
            driver.screen()
        )
    });
    driver.click(x, y);

    assert!(
        driver.screen_contains("SOURCE CONTROL"),
        "clicking Source Control's activity-bar icon via the real click path \
         must reclaim the header from the Settings bottom item:\n{}",
        driver.screen()
    );
    assert!(
        !driver.screen_contains("Settings"),
        "the stale Settings header must not still be showing once Source \
         Control reclaims the sidebar:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("Panel: panel:git"),
        "on_shell_event_ctx(PanelChanged) must fire for the reclaiming click:\n{}",
        driver.screen()
    );
}

/// `ctx.shell_mut()` reaches the real `ShellView` instance `ShellAdapter`
/// renders — `AppShellDemo` binds `Ctrl+B` to `ctx.shell_mut().toggle_sidebar()`,
/// exactly the call a consumer like vimcode needs for a toggle-sidebar
/// keybinding. A `ShellApp` can now reach the rendered `ShellView` and push
/// state back to it. Driving this through `driver_with_shell` — the same
/// `ShellApp` → `ShellAdapter` → `ShellView` dispatch `run_with_shell` uses in
/// production — proves the fix on the real path.
#[test]
fn appshell_demo_ctrl_b_toggles_the_real_rendered_sidebar() {
    let config = AppShellDemo::config();
    let mut driver = driver_with_shell(AppShellDemo::new(), config, 100, 30);

    // Sidebar starts visible: the demo paints its sidebar-content
    // placeholder text into `layout.sidebar_content_bounds`, which is
    // `Some` only while the sidebar is shown.
    assert!(
        driver.screen_contains("(sidebar content"),
        "sidebar should be visible on the initial screen:\n{}",
        driver.screen()
    );

    let reaction = driver.ctrl_char('b');
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "Ctrl+B toggling the real ShellView must redraw"
    );
    assert!(
        !driver.screen_contains("(sidebar content"),
        "Ctrl+B must hide the sidebar that ShellAdapter actually renders, \
         not a shadow copy:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("Sidebar hidden (Ctrl+B via ctx.shell_mut())"),
        "status line should confirm the toggle went through ctx.shell_mut():\n{}",
        driver.screen()
    );

    // Toggling again brings it back — proves `ctx.shell_mut()` mutates the
    // same live instance `render_content` reads from on the next frame,
    // round-tripping the real state rather than a one-way flag.
    let reaction = driver.ctrl_char('b');
    assert_eq!(reaction, Reaction::Redraw);
    assert!(
        driver.screen_contains("(sidebar content"),
        "a second Ctrl+B should show the sidebar again:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("Sidebar shown (Ctrl+B via ctx.shell_mut())"),
        "status line should confirm the second toggle:\n{}",
        driver.screen()
    );
}

/// `t` reveals/hides the title bar at runtime via
/// `ctx.shell_mut().set_title_bar_visible(..)`. Reserving that row shifts
/// everything below it down — `ShellView::compute_layout` re-derives
/// `sidebar_content_bounds` (and other layout bounds) from `band_y` on
/// every call rather than caching an offset, so this is a real layout
/// reflow. Tracking the sidebar-content label's row (rather than asserting
/// a hardcoded row number) is what makes this robust to the title bar's
/// exact height changing later.
#[test]
fn appshell_demo_t_toggles_title_bar_and_reflows_sidebar_content_row() {
    let config = AppShellDemo::config();
    let mut driver = driver_with_shell(AppShellDemo::new(), config, 100, 30);

    let before = driver
        .find_bounds("(sidebar content")
        .unwrap_or_else(|| panic!("sidebar content label not painted:\n{}", driver.screen()));

    let reaction = driver.type_char('t');
    assert_eq!(reaction, Reaction::Redraw, "'t' should redraw");
    let shown_screen = driver.screen();
    assert!(
        shown_screen.contains("Title bar shown (t)"),
        "status line should confirm the title bar was revealed:\n{shown_screen}"
    );
    let shown = driver
        .find_bounds("(sidebar content")
        .unwrap_or_else(|| panic!("sidebar content label not painted after 't':\n{shown_screen}"));
    assert!(
        shown.y > before.y,
        "reserving the title bar row should push the sidebar content row down: \
         before y={}, after y={}\n{shown_screen}",
        before.y,
        shown.y
    );

    let reaction = driver.type_char('t');
    assert_eq!(reaction, Reaction::Redraw, "second 't' should redraw");
    let hidden_screen = driver.screen();
    assert!(
        hidden_screen.contains("Title bar hidden (t)"),
        "status line should confirm the title bar was hidden again:\n{hidden_screen}"
    );
    let restored = driver.find_bounds("(sidebar content").unwrap_or_else(|| {
        panic!("sidebar content label not painted after second 't':\n{hidden_screen}")
    });
    assert_eq!(
        restored.y, before.y,
        "hiding the title bar again should restore the sidebar content row to its \
         original position:\n{hidden_screen}"
    );
}

/// `ShellApp::on_shell_event_ctx` receives a `&ShellContext`, so an app can
/// push state back into the real `ShellView` on the *same* frame the shell
/// event fires — no intervening `ShellApp::handle` dispatch required.
/// `AppShellDemo::on_shell_event_ctx` reveals the title bar via
/// `ctx.shell_mut().set_title_bar_visible(true)` the moment a PanelChanged
/// event fires. Before this feature, `ShellAdapter::handle` returned
/// immediately after calling the old one-argument `on_shell_event(&shell_ev)`
/// — with no `ShellContext` parameter for the app to mutate the shell
/// through — so a title-bar reveal had no way to land before that
/// `Reaction::Redraw` painted the frame. Driving the programmatic switch
/// with a single `type_char` call and asserting the reserved title-bar row
/// is already visible in the very next rendered frame proves the fix lands
/// synchronously within that one dispatch.
#[test]
fn appshell_demo_on_shell_event_pushes_title_bar_state_same_frame() {
    let config = AppShellDemo::config();
    let mut driver = driver_with_shell(AppShellDemo::new(), config, 100, 30);

    // Title bar starts hidden: no `.with_title_bar(..)` in `config()`.
    let before = driver
        .find_bounds("(sidebar content")
        .unwrap_or_else(|| panic!("sidebar content label not painted:\n{}", driver.screen()));

    // A single event dispatch: `p` queues a programmatic switch to
    // panel:git, which `ShellAdapter::handle` applies (via
    // `apply_requested_panel` → `notify_shell_event`) *within this same
    // call* — including the `on_shell_event_ctx` notification that reveals
    // the title bar. No second `type_char`/event is involved.
    let reaction = driver.type_char('p');
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "queuing + applying the programmatic switch must redraw"
    );

    let screen = driver.screen();
    assert!(
        screen.contains("SOURCE CONTROL"),
        "the programmatic switch itself must still take effect:\n{screen}"
    );

    // The title bar row must already be reserved in this very frame —
    // proven the same way the `t`-key test proves it: the sidebar content
    // label's row shifted down from its title-bar-hidden position.
    let after = driver
        .find_bounds("(sidebar content")
        .unwrap_or_else(|| panic!("sidebar content label not painted after 'p':\n{screen}"));
    assert!(
        after.y > before.y,
        "on_shell_event_ctx's ctx.shell_mut().set_title_bar_visible(true) must reserve the \
         title bar row on the same frame PanelChanged fires — before y={}, after y={}:\n{screen}",
        before.y,
        after.y
    );
}

// ─── DialogTableDemo: table layout in dialog ────────────────────────────────

/// Initial screen renders dialog title and table headers.
///
/// Verifies that the `DialogTable` rasteriser paints the column header labels
/// and at least one data row. Uses a wide terminal (100 cols) so the table is
/// not clipped.
#[test]
fn dialog_table_initial_screen_paints_headers_and_rows() {
    let driver = TuiDriver::new(DialogTableDemo::new(), 100, 30);
    let screen = driver.screen();
    // Title.
    assert!(
        driver.screen_contains("Keybindings"),
        "dialog title should appear:\n{screen}"
    );
    // Column headers.
    assert!(
        driver.screen_contains("Key"),
        "table 'Key' header should be painted:\n{screen}"
    );
    assert!(
        driver.screen_contains("Action"),
        "table 'Action' header should be painted:\n{screen}"
    );
    // At least one data row.
    assert!(
        driver.screen_contains("Stage hunk"),
        "data row 'Stage hunk' should be painted:\n{screen}"
    );
}

/// The column separator `│` appears between header columns.
#[test]
fn dialog_table_paints_column_separator() {
    let driver = TuiDriver::new(DialogTableDemo::new(), 100, 30);
    let screen = driver.screen();
    assert!(
        screen.contains('│'),
        "column separator '│' should be in the rendered table:\n{screen}"
    );
}

/// Pressing `q` exits the dialog demo.
#[test]
fn dialog_table_q_exits() {
    let mut driver = TuiDriver::new(DialogTableDemo::new(), 100, 30);
    assert!(!driver.exited(), "should not be exited initially");
    driver.type_char('q');
    assert!(driver.exited(), "'q' should exit the dialog demo");
}

/// Pressing Esc exits the dialog demo.
#[test]
fn dialog_table_esc_exits() {
    let mut driver = TuiDriver::new(DialogTableDemo::new(), 100, 30);
    driver.press_named(NamedKey::Escape);
    assert!(driver.exited(), "Esc should exit the dialog demo");
}

// ─── FormDialogApp: DialogInput::Form in a Dialog ──────────────────────────

fn form_dialog_shift_tab(driver: &mut TuiDriver<FormDialogApp>) -> Reaction {
    driver.dispatch(UiEvent::KeyPressed {
        key: Key::Named(NamedKey::Tab),
        modifiers: Modifiers {
            shift: true,
            ..Modifiers::default()
        },
        repeat: false,
    })
}

/// Initial screen renders the dialog title and both form field labels,
/// plus the Cancel/Create buttons.
#[test]
fn form_dialog_initial_screen_paints_title_fields_and_buttons() {
    let driver = TuiDriver::new(FormDialogApp::new(), 60, 20);
    let screen = driver.screen();
    assert!(
        driver.screen_contains("Create milestone"),
        "dialog title should appear:\n{screen}"
    );
    assert!(
        driver.screen_contains("Name"),
        "Name field label should be painted:\n{screen}"
    );
    assert!(
        driver.screen_contains("Description"),
        "Description field label should be painted:\n{screen}"
    );
    assert!(
        driver.screen_contains("Cancel"),
        "Cancel button should be painted:\n{screen}"
    );
    assert!(
        driver.screen_contains("Create"),
        "Create button should be painted:\n{screen}"
    );
}

/// Typing while the Name field has initial focus edits that field, not
/// the Description field.
#[test]
fn form_dialog_typing_edits_the_focused_name_field() {
    let mut driver = TuiDriver::new(FormDialogApp::new(), 60, 20);
    driver.type_char('A');
    driver.type_char('l');
    driver.type_char('p');
    driver.type_char('h');
    driver.type_char('a');
    assert!(
        driver.screen_contains("Alpha"),
        "typed text should appear in the Name field:\n{}",
        driver.screen()
    );
}

/// Tab cycles focus: Name -> Description -> Cancel -> Create -> (wraps)
/// Name, a single order across the form and the dialog's buttons.
#[test]
fn form_dialog_tab_cycles_through_fields_then_buttons_then_wraps() {
    let mut driver = TuiDriver::new(FormDialogApp::new(), 60, 20);
    assert!(driver.app().form_focused());
    driver.press_named(NamedKey::Tab); // Name -> Description
    assert!(driver.app().form_focused());
    driver.press_named(NamedKey::Tab); // Description -> Cancel
    assert!(!driver.app().form_focused());
    assert_eq!(
        driver.app().focused_button_id().map(|id| id.as_str()),
        Some("cancel")
    );
    driver.press_named(NamedKey::Tab); // Cancel -> Create
    assert_eq!(
        driver.app().focused_button_id().map(|id| id.as_str()),
        Some("create")
    );
    driver.press_named(NamedKey::Tab); // Create -> (wraps) Name
    assert!(driver.app().form_focused());
}

/// Shift-Tab from the first field (Name) moves focus straight to the
/// last button (Create), the reverse of the forward wrap.
#[test]
fn form_dialog_shift_tab_from_first_field_focuses_last_button() {
    let mut driver = TuiDriver::new(FormDialogApp::new(), 60, 20);
    form_dialog_shift_tab(&mut driver);
    assert_eq!(
        driver.app().focused_button_id().map(|id| id.as_str()),
        Some("create")
    );
}

/// Tabbing to the Create button and pressing Enter submits the form —
/// the app reads back its own canonical Name/Description state and
/// shows it as a status line above the form.
#[test]
fn form_dialog_enter_on_focused_create_button_submits_the_form() {
    let mut driver = TuiDriver::new(FormDialogApp::new(), 60, 20);
    driver.type_char('A');
    driver.type_char('B');
    driver.press_named(NamedKey::Tab); // Name -> Description
    driver.press_named(NamedKey::Tab); // Description -> Cancel
    driver.press_named(NamedKey::Tab); // Cancel -> Create
    driver.press_named(NamedKey::Enter);
    assert!(
        driver.screen_contains("Created:"),
        "submitting should show a status line:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("AB"),
        "the status line should carry back the typed Name value:\n{}",
        driver.screen()
    );
    assert!(!driver.exited(), "Create should not exit the demo");
}

/// Clicking Cancel exits the demo, same as the message-dialog
/// convention.
#[test]
fn form_dialog_cancel_button_click_exits() {
    let mut driver = TuiDriver::new(FormDialogApp::new(), 60, 20);
    let (cx, cy) = driver
        .find("Cancel")
        .expect("Cancel button should be on screen");
    driver.click(cx, cy);
    assert!(driver.exited(), "clicking Cancel should exit the demo");
}

/// Escape always resolves to Cancel and exits, regardless of focus.
#[test]
fn form_dialog_esc_exits() {
    let mut driver = TuiDriver::new(FormDialogApp::new(), 60, 20);
    driver.press_named(NamedKey::Escape);
    assert!(driver.exited(), "Esc should exit the form dialog demo");
}

/// `q` quits once focus has moved off the form onto a button — typing
/// `q` while a field is focused must insert the character instead.
#[test]
fn form_dialog_q_quits_only_once_a_button_has_focus() {
    let mut driver = TuiDriver::new(FormDialogApp::new(), 60, 20);
    driver.type_char('q');
    assert!(
        !driver.exited(),
        "'q' while the Name field is focused should type, not quit"
    );
    assert!(
        driver.screen_contains('q'.to_string().as_str()),
        "'q' should have been typed into the Name field:\n{}",
        driver.screen()
    );
    driver.press_named(NamedKey::Tab); // Name -> Description
    driver.press_named(NamedKey::Tab); // Description -> Cancel
    driver.type_char('q');
    assert!(driver.exited(), "'q' with a button focused should quit");
}

/// Re-entering the form from a button (Shift-Tab backward off the first
/// button) must surface `FormAction(FocusChanged)` so the app's own
/// `focused_field` mirror — which it feeds back via `set_form` every
/// frame, per this controller's documented contract — stays in sync.
/// Without it, typing right after re-entering the form would land in
/// whichever field the app's stale mirror still names, not the one
/// actually focused.
#[test]
fn form_dialog_entering_form_from_a_button_keeps_the_apps_focus_mirror_in_sync() {
    let mut driver = TuiDriver::new(FormDialogApp::new(), 60, 20);
    form_dialog_shift_tab(&mut driver); // Name -> (wraps) Create
    form_dialog_shift_tab(&mut driver); // Create -> Cancel
    form_dialog_shift_tab(&mut driver); // Cancel -> (wraps back) Description
    assert!(
        driver.app().form_focused(),
        "third shift-tab should land back on the form"
    );
    assert_eq!(
        driver
            .app()
            .form()
            .and_then(|f| f.focused_field)
            .map(|id| id.as_str()),
        Some("description"),
        "focus should land on the last field (Description)"
    );
    driver.type_char('a');
    driver.type_char('b');
    driver.type_char('c');
    let form = driver.app().form().expect("dialog should have a form set");
    let name_value = form
        .fields
        .iter()
        .find(|f| f.id.as_str() == "name")
        .and_then(|f| match &f.kind {
            FieldKind::TextInput { value, .. } => Some(value.clone()),
            _ => None,
        })
        .unwrap();
    let description_value = form
        .fields
        .iter()
        .find(|f| f.id.as_str() == "description")
        .and_then(|f| match &f.kind {
            FieldKind::TextArea { value, .. } => Some(value.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        name_value, "",
        "typed text must not leak into the Name field (stale focus mirror)"
    );
    assert_eq!(
        description_value, "abc",
        "typed text should land in the actually-focused Description field"
    );
}

/// `DialogInput::Form`'s input slot must be tall enough for a
/// `TextArea`'s `visible_rows`, not a flat one-row-per-field estimate —
/// otherwise a multi-line field's extra rows are clipped and never
/// reach the screen.
#[test]
fn form_dialog_text_area_renders_more_than_its_single_top_row() {
    let mut driver = TuiDriver::new(FormDialogApp::new(), 60, 20);
    driver.press_named(NamedKey::Tab); // Name -> Description
    driver.type_char('L');
    driver.type_char('1');
    driver.dispatch(UiEvent::KeyPressed {
        key: Key::Named(NamedKey::Enter), // TextArea: Enter inserts a newline
        modifiers: Modifiers::default(),
        repeat: false,
    });
    driver.type_char('L');
    driver.type_char('2');
    let screen = driver.screen();
    assert!(
        screen.contains("L1") && screen.contains("L2"),
        "both TextArea lines should be visible, not clipped to one row:\n{screen}"
    );
}

/// Shell-runner path: Ctrl-A selects all content lines, Ctrl-C copies them.
///
/// Verifies the select-all fallback path works when the app is driven through
/// `ShellAdapter` (the `run_with_shell` code path).
#[test]
fn shell_runner_path_ctrl_a_selects_all() {
    let config = SelectionDemo::config();
    let mut driver = driver_with_shell(SelectionDemo::new(), config, 80, 24);

    // No drag — just Ctrl-A then Ctrl-C.
    driver.ctrl_char('a');
    driver.ctrl_char('c');
    let screen = driver.screen();
    assert!(
        screen.contains("Copied:"),
        "Ctrl-A + Ctrl-C via run_with_shell path must copy all content:\n{screen}"
    );
    assert!(
        screen.contains("quick") || screen.contains("brown"),
        "copied preview should contain text from the first content line:\n{screen}"
    );
}

// ─── TabGroupDemo: tab-click activation + keyboard exit ─────────────────────

/// Before the fix, `MouseDown` on a tab body primed a drag and returned early.
/// `MouseUp` at the same position (no cursor movement) reached
/// `handle_tab_drop`, which returned an empty `Vec` → status "tab drag
/// cancelled" — no activation.
///
/// After the fix, a down/up pair with no movement past `TAB_DRAG_THRESHOLD`
/// cancels the primed drag and falls through to `handle_click`, restoring
/// tab-activation behaviour.
#[test]
fn tab_group_click_inactive_tab_activates_it() {
    let mut driver = TuiDriver::new(TabGroupDemo::new(), 120, 30);

    // Initial state: "main.rs" (p0:t0) is active; "lib.rs" (p0:t1) is
    // the inactive second tab and must be visible in the tab bar.
    let before = driver.screen();
    let (x, y) = driver
        .find("lib.rs")
        .unwrap_or_else(|| panic!("lib.rs tab must be visible on initial render:\n{before}"));

    // Plain click: mouse-down then mouse-up at the exact same position —
    // no MouseMoved in between, so the drag stays in the pending state and
    // the threshold is never crossed.
    driver.mouse_down(x, y);
    driver.mouse_up(x, y);

    let after = driver.screen();
    assert!(
        after.contains("activated tab"),
        "clicking lib.rs should activate it (status bar must say 'activated tab …'):\n{after}"
    );
}

#[test]
fn tab_group_q_exits() {
    let mut driver = TuiDriver::new(TabGroupDemo::new(), 120, 30);
    driver.type_char('q');
    assert!(driver.exited(), "'q' should exit the tab group demo");
}

/// Ctrl-W is the keyboard equivalent of clicking a tab's `×`
/// — before this fix there was no key path to close a tab at all. Closing
/// "main.rs" (the active tab in the focused pane) must promote "lib.rs"
/// (the next tab in the same pane) and leave the second pane's
/// "Cargo.toml" untouched — the same outcome the mouse-driven close
/// produces, with no mouse step anywhere in this test.
#[test]
fn tab_group_ctrl_w_closes_active_tab_and_promotes_next() {
    let mut driver = TuiDriver::new(TabGroupDemo::new(), 120, 30);
    let before = driver.screen();
    assert!(before.contains("main.rs content"), "{before}");
    assert!(before.contains("lib.rs"), "{before}");

    driver.ctrl_char('w');

    let after = driver.screen();
    assert!(
        !after.contains("main.rs"),
        "Ctrl-W should close the active tab (main.rs):\n{after}"
    );
    assert!(
        after.contains("lib.rs content"),
        "closing main.rs should promote lib.rs, the next tab in the same pane:\n{after}"
    );
    assert!(
        after.contains("Cargo.toml content"),
        "the second pane must be untouched by a close in the first:\n{after}"
    );
}

// ─── ToolbarApp: focus, Tab, Enter, click ───────────────────────────────────

#[test]
fn toolbar_initial_screen_paints_action_buttons() {
    // Confirm the four action-button labels are all visible after the
    // first render — no interaction required.
    let driver = TuiDriver::new(ToolbarApp::new(), 120, 10);
    let screen = driver.screen();
    assert!(driver.screen_contains("Pause"), "Pause button:\n{screen}");
    assert!(driver.screen_contains("Filter"), "Filter button:\n{screen}");
    assert!(driver.screen_contains("Reset"), "Reset button:\n{screen}");
    // "Debug" is disabled but must still be visible (dimmed).
    assert!(
        driver.screen_contains("Debug"),
        "Debug (disabled) button:\n{screen}"
    );
}

/// The "Align" `Group` paints a visible caption under its shared
/// bracket, distinct from "Left"/"Right" (the children's own labels) —
/// the `ToolbarButton::Group::caption` field this demo exercises.
#[test]
fn toolbar_group_caption_paints_under_the_bracket() {
    let driver = TuiDriver::new(ToolbarApp::new(), 120, 10);
    let screen = driver.screen();
    assert!(
        driver.screen_contains("Align"),
        "the group's own caption:\n{screen}"
    );
    assert!(driver.screen_contains("Left"), "left child:\n{screen}");
    assert!(driver.screen_contains("Right"), "right child:\n{screen}");

    let (_, caption_y) = driver
        .find("Align")
        .unwrap_or_else(|| panic!("caption must be locatable:\n{screen}"));
    let (_, left_y) = driver
        .find("Left")
        .unwrap_or_else(|| panic!("Left child must be locatable:\n{screen}"));
    assert_ne!(
        caption_y, left_y,
        "the caption paints on its own row, separate from the children:\n{screen}"
    );
}

/// Clicking either child of the "Align" group flips which one is
/// `is_active` — the same toggle-group click round-trip a standalone
/// exclusive `Group` already gets, now with a caption painted alongside
/// it.
#[test]
fn toolbar_group_caption_click_on_child_still_dispatches() {
    let mut driver = TuiDriver::new(ToolbarApp::new(), 120, 10);

    let before = driver.screen();
    let (x, y) = driver
        .find("Right")
        .unwrap_or_else(|| panic!("Right child must be visible:\n{before}"));
    driver.mouse_down(x, y);
    driver.mouse_up(x, y);

    let after = driver.screen();
    assert!(
        after.contains("Align right"),
        "clicking Right should update the status line:\n{after}"
    );
    // The caption must still be there after the click re-render.
    assert!(
        after.contains("Align"),
        "the caption survives a click re-render:\n{after}"
    );
}

/// A click on the "Align" caption's own text must never fire the group —
/// the caption is a label, not a button, even though it paints inside
/// the group's shared bracket on a row the children themselves own in
/// the demo's 3-row toolbar slot.
#[test]
fn toolbar_group_caption_click_dispatches_nothing() {
    let mut driver = TuiDriver::new(ToolbarApp::new(), 120, 10);

    let before = driver.screen();
    let (x, y) = driver
        .find("Align")
        .unwrap_or_else(|| panic!("caption must be visible:\n{before}"));
    driver.mouse_down(x, y);
    driver.mouse_up(x, y);

    let after = driver.screen();
    assert_eq!(
        before, after,
        "clicking the caption text must not change anything on screen"
    );
    assert!(
        !after.contains("Align left") && !after.contains("Align right"),
        "clicking the caption must not dispatch either child:\n{after}"
    );
}

/// Every [`ToolbarVAlign`] the demo's `v` key cycles through still leaves
/// the group's caption on screen — [`toolbar_app::ToolbarApp`]'s 3-row
/// slot has room for it on `Top`, `Center` and `Bottom` alike.
#[test]
fn toolbar_group_caption_survives_every_valign() {
    let mut driver = TuiDriver::new(ToolbarApp::new(), 120, 10);
    assert!(
        driver.screen_contains("Align"),
        "Top (the initial valign):\n{}",
        driver.screen()
    );

    driver.type_char('v');
    assert!(
        driver.screen_contains("Align"),
        "Center:\n{}",
        driver.screen()
    );

    driver.type_char('v');
    assert!(
        driver.screen_contains("Align"),
        "Bottom:\n{}",
        driver.screen()
    );
}

#[test]
fn toolbar_tab_moves_focus_to_first_enabled_button() {
    // Initially no button is focused. First Tab should land on the first
    // *enabled* action button (index 1: "Pause", because "Continue" starts
    // disabled when running == true).
    let mut driver = TuiDriver::new(ToolbarApp::new(), 120, 10);
    driver.press_named(NamedKey::Tab);
    // Status bar should confirm what was focused.
    assert!(
        driver.screen_contains("Focused:"),
        "after Tab the status should say 'Focused: …':\n{}",
        driver.screen()
    );
}

#[test]
fn toolbar_tab_cycles_through_enabled_buttons() {
    // Pressing Tab repeatedly should cycle focus through all enabled buttons
    // and eventually wrap back to the first one. We don't assert exact order
    // here — just that each Tab changes the status message.
    let mut driver = TuiDriver::new(ToolbarApp::new(), 120, 10);

    driver.press_named(NamedKey::Tab);
    let after_tab1 = driver.screen();
    driver.press_named(NamedKey::Tab);
    let after_tab2 = driver.screen();
    driver.press_named(NamedKey::Tab);
    let after_tab3 = driver.screen();

    // Each Tab should produce a different status line (focus moved).
    assert_ne!(
        after_tab1, after_tab2,
        "second Tab should move focus to a different button"
    );
    assert_ne!(after_tab2, after_tab3, "third Tab should move focus again");
}

#[test]
fn toolbar_shift_tab_goes_backward() {
    // Pressing Tab then Shift-Tab should move focus forward then back,
    // ending up on the same button as the first Tab.
    //
    // Shift-Tab is dispatched as `NamedKey::BackTab` (no shift modifier) —
    // that is exactly what crossterm, GTK, and macOS backends emit for the
    // real Shift-Tab keypress. Using BackTab here covers the real terminal
    // path and prevents the false-green that a synthetic Tab+shift event
    // would produce (Tab+shift was swallowed silently by the old handler).
    let mut driver = TuiDriver::new(ToolbarApp::new(), 120, 10);

    driver.press_named(NamedKey::Tab);
    let after_tab = driver.screen();

    driver.press_named(NamedKey::Tab);
    // Now focused on the second button — BackTab should go back to the first.
    driver.press_named(NamedKey::BackTab);

    let after_shift_tab = driver.screen();
    assert_eq!(
        after_tab, after_shift_tab,
        "Shift-Tab (BackTab) should return focus to the same button Tab first landed on"
    );
}

#[test]
fn toolbar_enter_activates_focused_button() {
    // Tab to first focused button (Pause in the default running==true
    // state), then Enter — the status bar should reflect the Pause action.
    let mut driver = TuiDriver::new(ToolbarApp::new(), 120, 10);
    driver.press_named(NamedKey::Tab);
    // First focused button when running==true is "Pause" (index 1).
    driver.press_named(NamedKey::Enter);
    assert!(
        driver.screen_contains("Paused"),
        "Enter on focused Pause button should show 'Paused' in status:\n{}",
        driver.screen()
    );
}

// ─── PaletteDualModeApp: dual-mode palette ───────────────────────────────────

#[test]
fn palette_dual_mode_initial_screen_shows_list_mode_with_branches() {
    // On startup the picker is open in List mode showing the branch list.
    let driver = TuiDriver::new(PaletteDualModeApp::new(), 100, 30);
    let screen = driver.screen();

    // The [L] mode badge appears in the title bar.
    assert!(
        driver.screen_contains("[L]"),
        "list-mode badge '[L]' should be visible on startup:\n{screen}"
    );
    // At least one branch name should be painted in the item list.
    assert!(
        driver.screen_contains("main"),
        "branch 'main' should appear in the initial list:\n{screen}"
    );
    assert!(
        driver.screen_contains("develop"),
        "branch 'develop' should appear in the initial list:\n{screen}"
    );
}

#[test]
fn toolbar_disabled_buttons_skipped_by_tab() {
    // The "Debug" button is always disabled. Tab should never produce
    // a status line that says "Focused: Debug".
    let mut driver = TuiDriver::new(ToolbarApp::new(), 120, 10);
    // Press Tab enough times to wrap around all focusable buttons.
    for _ in 0..10 {
        driver.press_named(NamedKey::Tab);
        assert!(
            !driver.screen_contains("Focused: Debug"),
            "Tab must never focus the disabled Debug button:\n{}",
            driver.screen()
        );
    }
}

#[test]
fn toolbar_click_fires_action_without_focus() {
    // Clicking a visible button directly (no Tab needed) should fire the
    // action — hover/click path is independent of keyboard focus.
    let mut driver = TuiDriver::new(ToolbarApp::new(), 120, 10);

    let before = driver.screen();
    let (x, y) = driver
        .find("Filter")
        .unwrap_or_else(|| panic!("Filter button must be visible:\n{before}"));
    driver.click(x, y);

    assert!(
        driver.screen_contains("Filter"),
        "clicking Filter should update the status:\n{}",
        driver.screen()
    );
}

#[test]
fn palette_dual_mode_tab_switches_to_input_mode() {
    // Pressing Tab should toggle from List mode to Input mode, which:
    // - changes the mode badge from [L] to [I]
    // - hides the item list rows
    let mut driver = TuiDriver::new(PaletteDualModeApp::new(), 100, 30);

    let before = driver.screen();
    assert!(before.contains("[L]"), "starts in list mode:\n{before}");

    driver.press_named(NamedKey::Tab);
    let after = driver.screen();

    assert!(
        after.contains("[I]"),
        "after Tab, input-mode badge '[I]' should be visible:\n{after}"
    );
    // In Input mode the item list is suppressed — branch names should not
    // appear as selectable rows in the palette body.
    assert!(
        !after.contains("develop"),
        "item rows should be hidden in Input mode:\n{after}"
    );
}

/// Clicking a palette entry changes the selection (the `▶ ` marker moves to
/// the clicked row), not just arrow keys. Before this, palette mouse events
/// never reached the controller.
#[test]
fn palette_dual_mode_click_selects_item() {
    let mut driver = TuiDriver::new(PaletteDualModeApp::new(), 100, 30);

    let before = driver.screen();
    assert!(
        before.contains("▶ main"),
        "selection starts on the first branch ('main'):\n{before}"
    );

    let (x, y) = driver
        .find("develop")
        .unwrap_or_else(|| panic!("branch 'develop' must be visible:\n{before}"));
    driver.click(x, y);

    let after = driver.screen();
    assert!(
        after.contains("▶ develop"),
        "clicking 'develop' should move the selection marker to its row:\n{after}"
    );
    assert!(
        !after.contains("▶ main"),
        "the previous selection marker should move off 'main':\n{after}"
    );
}

#[test]
fn toolbar_q_exits() {
    let mut driver = TuiDriver::new(ToolbarApp::new(), 120, 10);
    driver.type_char('q');
    assert!(driver.exited(), "'q' should exit the toolbar demo");
}

/// A `ToolbarButton::Action` icon can carry a Nerd-Font glyph *and* a
/// distinct ASCII fallback, with the backend's `nerd_fonts_enabled` flag
/// choosing which one paints. `ToolbarApp` registers
/// `Icon::new("\u{f0b0}", "*")` for Filter and `Icon::new("\u{f021}", "%")`
/// for Reset, and bakes them in with `ToolbarIcons::apply`.
#[test]
fn toolbar_n_swaps_registered_icons_between_ascii_fallback_and_nerd_glyph() {
    let mut driver = TuiDriver::new(ToolbarApp::new(), 120, 10);

    // Nerd fonts start off → the ASCII fallback halves paint.
    let ascii = driver.screen();
    assert!(
        driver.screen_contains("* Filter"),
        "Filter must paint its ASCII fallback with nerd fonts off:\n{ascii}"
    );
    assert!(
        driver.screen_contains("% Reset"),
        "Reset must paint its ASCII fallback with nerd fonts off:\n{ascii}"
    );
    assert!(
        !driver.screen_contains("\u{f0b0}"),
        "the Nerd glyph must not paint with nerd fonts off:\n{ascii}"
    );

    driver.type_char('n');

    let nerd = driver.screen();
    assert!(
        driver.screen_contains("\u{f0b0} Filter"),
        "Filter must paint its Nerd glyph after 'n':\n{nerd}"
    );
    assert!(
        driver.screen_contains("\u{f021} Reset"),
        "Reset must paint its Nerd glyph after 'n':\n{nerd}"
    );
    assert!(
        !driver.screen_contains("* Filter"),
        "the override replaces the fallback outright, it doesn't paint both:\n{nerd}"
    );

    // Buttons with no registered override are untouched by the flag —
    // the byte-identical-to-pre-#913 guarantee for every existing bar.
    assert!(
        driver.screen_contains("\u{23F8} Pause"),
        "Pause has no override, so its own icon paints on either flag:\n{nerd}"
    );
}

/// The same override must move the *hit regions*, not just the pixels:
/// clicking Reset has to keep working after a preceding button's icon
/// changed width. This is the layout/paint agreement `ToolbarIcons::apply`
/// buys by resolving once, before layout.
#[test]
fn toolbar_click_still_hits_reset_after_the_nerd_glyph_swap() {
    let mut driver = TuiDriver::new(ToolbarApp::new(), 120, 10);
    driver.type_char('n');

    // Put the demo into a state Reset visibly changes: pause it.
    driver.type_char('2');
    let paused = driver.screen();
    assert!(
        driver.screen_contains("paused"),
        "precondition: demo is paused:\n{paused}"
    );

    let (x, y) = driver
        .find("Reset")
        .unwrap_or_else(|| panic!("Reset button must be visible:\n{paused}"));
    driver.mouse_down(x, y);
    driver.mouse_up(x, y);

    assert!(
        driver.screen_contains("running"),
        "clicking Reset must fire — the hit region has to follow the resolved \
         icon widths:\n{}",
        driver.screen()
    );
}

/// `v` cycles the toolbar's `ToolbarVAlign` Top → Center → Bottom → Top.
/// The toolbar's slot is reserved at 3 rows precisely so this is observable
/// — the painted row of "Pause" must move down, then down again, then back to
/// where it started. Every assertion locates "Pause" fresh via `find_bounds`.
#[test]
fn toolbar_v_cycles_valign_and_moves_the_button_row() {
    let mut driver = TuiDriver::new(ToolbarApp::new(), 120, 10);

    let top_y = driver
        .find_bounds("Pause")
        .unwrap_or_else(|| panic!("Pause button must be visible:\n{}", driver.screen()))
        .y;

    driver.type_char('v');
    assert!(
        driver.screen_contains("valign:Center"),
        "status line should name the new alignment:\n{}",
        driver.screen()
    );
    let center_y = driver
        .find_bounds("Pause")
        .unwrap_or_else(|| panic!("Pause button must stay visible:\n{}", driver.screen()))
        .y;
    assert!(
        center_y > top_y,
        "Center should paint lower than Top (top_y={top_y}, center_y={center_y})"
    );

    driver.type_char('v');
    assert!(
        driver.screen_contains("valign:Bottom"),
        "status line should name the new alignment:\n{}",
        driver.screen()
    );
    let bottom_y = driver
        .find_bounds("Pause")
        .unwrap_or_else(|| panic!("Pause button must stay visible:\n{}", driver.screen()))
        .y;
    assert!(
        bottom_y > center_y,
        "Bottom should paint lower than Center (center_y={center_y}, bottom_y={bottom_y})"
    );

    // Wraps back to Top.
    driver.type_char('v');
    assert!(
        driver.screen_contains("valign:Top"),
        "status line should name the new alignment:\n{}",
        driver.screen()
    );
    let wrapped_y = driver
        .find_bounds("Pause")
        .unwrap_or_else(|| panic!("Pause button must stay visible:\n{}", driver.screen()))
        .y;
    assert_eq!(
        wrapped_y, top_y,
        "cycling back to Top should repaint at the original row"
    );
}

// ─── ToolbarButtonSizeDemo: `ButtonSize::Large` stacked Action ──────────────

/// Both actions are visible on first paint, and `size:Large` (the demo's
/// initial state) is already named on the status line.
#[test]
fn toolbar_button_size_initial_screen_paints_both_actions() {
    let driver = TuiDriver::new(ToolbarButtonSizeDemo::new(), 40, 10);
    let screen = driver.screen();
    assert!(driver.screen_contains("New"), "New button:\n{screen}");
    assert!(driver.screen_contains("Open"), "Open button:\n{screen}");
    assert!(
        driver.screen_contains("size:Large"),
        "status line:\n{screen}"
    );
}

/// `ButtonSize::Large` stacks the "New" button's icon and label onto two
/// different rows — `find_bounds` locates each independently, so the
/// label's row must sit strictly below the icon's.
#[test]
fn toolbar_button_size_large_stacks_icon_above_label() {
    let driver = TuiDriver::new(ToolbarButtonSizeDemo::new(), 40, 10);
    let icon_y = driver
        .find_bounds("+")
        .unwrap_or_else(|| panic!("icon must be visible:\n{}", driver.screen()))
        .y;
    let label_y = driver
        .find_bounds("New")
        .unwrap_or_else(|| panic!("label must be visible:\n{}", driver.screen()))
        .y;
    assert!(
        label_y > icon_y,
        "label row ({label_y}) must paint below the icon row ({icon_y}):\n{}",
        driver.screen()
    );
}

/// `l` toggles the "New" button back to `ButtonSize::Normal` — its icon
/// and label return to the same (single) row.
#[test]
fn toolbar_button_size_l_toggles_back_to_normal() {
    let mut driver = TuiDriver::new(ToolbarButtonSizeDemo::new(), 40, 10);
    driver.type_char('l');
    assert!(
        driver.screen_contains("size:Normal"),
        "status line after toggling:\n{}",
        driver.screen()
    );
    let icon_y = driver
        .find_bounds("+")
        .unwrap_or_else(|| panic!("icon must be visible:\n{}", driver.screen()))
        .y;
    let label_y = driver
        .find_bounds("New")
        .unwrap_or_else(|| panic!("label must be visible:\n{}", driver.screen()))
        .y;
    assert_eq!(
        label_y,
        icon_y,
        "Normal size paints icon and label on the same row:\n{}",
        driver.screen()
    );
}

/// Clicking the "Open" button (plain side-by-side `Action`, never
/// affected by the "New" button's own size toggle) still fires. The
/// "Open" button's own label is on screen (in the toolbar row)
/// whether or not the click landed, so this reads the status-line row
/// specifically — `dispatch`'s `last_message` — rather than
/// `screen_contains`, which can't tell a fired click apart from an
/// unfired one here.
#[test]
fn toolbar_button_size_click_open_fires() {
    let mut driver = TuiDriver::new(ToolbarButtonSizeDemo::new(), 40, 10);
    let status_line_before = driver
        .screen()
        .lines()
        .last()
        .unwrap_or_default()
        .to_string();
    assert!(
        !status_line_before.contains("Open"),
        "status line must not already name the button before any click: {status_line_before:?}"
    );
    let (x, y) = driver
        .find("Open")
        .unwrap_or_else(|| panic!("Open button must be visible:\n{}", driver.screen()));
    driver.click(x, y);
    let status_line_after = driver
        .screen()
        .lines()
        .last()
        .unwrap_or_default()
        .to_string();
    assert!(
        status_line_after.contains("Open"),
        "status line after click must name the fired button: {status_line_after:?}"
    );
}

/// The `Large` "New" button is one clickable item spanning both of its
/// rows: a click on the icon row and a click on the label row each
/// dispatch `demo:new`, which names "New" on the status line.
#[test]
fn toolbar_button_size_click_large_new_fires_from_either_row() {
    fn status_line(driver: &TuiDriver<ToolbarButtonSizeDemo>) -> String {
        driver
            .screen()
            .lines()
            .last()
            .unwrap_or_default()
            .to_string()
    }

    for target in ["+", "New"] {
        let mut driver = TuiDriver::new(ToolbarButtonSizeDemo::new(), 40, 10);
        let before = status_line(&driver);
        assert!(
            !before.contains("New"),
            "status line must not already name the button: {before:?}"
        );
        let (x, y) = driver
            .find(target)
            .unwrap_or_else(|| panic!("{target:?} must be visible:\n{}", driver.screen()));
        driver.click(x, y);
        let after = status_line(&driver);
        assert!(
            after.contains("New"),
            "click on {target:?} at ({x}, {y}) must fire demo:new: {after:?}\n{}",
            driver.screen()
        );
    }
}

/// The `ToolbarButton::Group`'s own `Large` "Bold" child also stacks its
/// icon above its label on its own two rows — the same shape the
/// top-level "New" button gets, not a `Group`-only single-row fallback.
#[test]
fn toolbar_button_size_large_group_child_stacks_icon_above_label() {
    let driver = TuiDriver::new(ToolbarButtonSizeDemo::new(), 40, 10);
    let icon_y = driver
        .find_bounds("B")
        .unwrap_or_else(|| panic!("Bold icon must be visible:\n{}", driver.screen()))
        .y;
    let label_y = driver
        .find_bounds("Bold")
        .unwrap_or_else(|| panic!("Bold label must be visible:\n{}", driver.screen()))
        .y;
    assert!(
        label_y > icon_y,
        "label row ({label_y}) must paint below the icon row ({icon_y}):\n{}",
        driver.screen()
    );
    // The group's plain "Italic" sibling never stacks — both its icon
    // and label stay on the one row a non-`Large` child always gets.
    let italic_icon_y = driver
        .find_bounds("I")
        .unwrap_or_else(|| panic!("Italic icon must be visible:\n{}", driver.screen()))
        .y;
    let italic_label_y = driver
        .find_bounds("Italic")
        .unwrap_or_else(|| panic!("Italic label must be visible:\n{}", driver.screen()))
        .y;
    assert_eq!(
        italic_icon_y,
        italic_label_y,
        "a plain Action child paints on one row:\n{}",
        driver.screen()
    );
}

/// The `Group`'s `Large` "Bold" child is one clickable item spanning
/// both of its rows, same as the top-level "New" button.
#[test]
fn toolbar_button_size_click_large_group_child_fires_from_either_row() {
    fn status_line(driver: &TuiDriver<ToolbarButtonSizeDemo>) -> String {
        driver
            .screen()
            .lines()
            .last()
            .unwrap_or_default()
            .to_string()
    }

    for target in ["B", "Bold"] {
        let mut driver = TuiDriver::new(ToolbarButtonSizeDemo::new(), 40, 10);
        let before = status_line(&driver);
        assert!(
            !before.contains("Bold"),
            "status line must not already name the button: {before:?}"
        );
        let (x, y) = driver
            .find(target)
            .unwrap_or_else(|| panic!("{target:?} must be visible:\n{}", driver.screen()));
        driver.click(x, y);
        let after = status_line(&driver);
        assert!(
            after.contains("Bold"),
            "click on {target:?} at ({x}, {y}) must fire demo:bold: {after:?}\n{}",
            driver.screen()
        );
    }
}

/// "New"'s `spec.indicator` (a red swatch) tints its icon glyph's own
/// cell background — the TUI degrade for a colour-button bar a real
/// row has no spare line to paint under the icon — at both
/// [`ButtonSize::Normal`] (the initial state) and, after `l` toggles
/// it, [`ButtonSize::Large`]. "Open", with no `indicator`, keeps the
/// item's own resting background on its icon cell throughout.
#[test]
fn toolbar_button_size_indicator_tints_the_icon_cell_at_both_sizes() {
    let mut driver = TuiDriver::new(ToolbarButtonSizeDemo::new(), 40, 10);
    let expect_tinted = |driver: &TuiDriver<ToolbarButtonSizeDemo>| {
        let (nx, ny) = driver
            .find("+")
            .unwrap_or_else(|| panic!("New icon must be visible:\n{}", driver.screen()));
        let new_bg = driver
            .style_at(nx as u16, ny as u16)
            .expect("New icon cell must be on screen")
            .bg;
        assert_eq!(
            new_bg,
            quadraui::tui::testing::Color::Rgb(220, 20, 20),
            "New's icon cell must tint with its spec's indicator colour:\n{}",
            driver.screen()
        );
        let (ox, oy) = driver
            .find("o")
            .unwrap_or_else(|| panic!("Open icon must be visible:\n{}", driver.screen()));
        let open_bg = driver
            .style_at(ox as u16, oy as u16)
            .expect("Open icon cell must be on screen")
            .bg;
        assert_ne!(
            open_bg,
            new_bg,
            "Open carries no indicator, so its icon cell must not share New's tint:\n{}",
            driver.screen()
        );
    };

    expect_tinted(&driver); // ButtonSize::Normal, the initial state.
    driver.type_char('l');
    expect_tinted(&driver); // ButtonSize::Large, after the toggle.
}

// ─── ToolbarOverflowDemo: Clip / Wrap / Menu ────────────────────────────────

/// A 50-column driver makes the demo's (viewport-width/2, floored at 24)
/// toolbar rect 25 cells wide — narrower than the five buttons' combined
/// ~58 cells, so every mode below actually has something to overflow.
const OVERFLOW_DEMO_WIDTH: u16 = 50;

#[test]
fn toolbar_overflow_clip_shows_only_the_leading_buttons() {
    // Default mode is Clip: the bar paints as many leading buttons as
    // fit and clips the rest — no wrap, no `»`.
    let driver = TuiDriver::new(ToolbarOverflowDemo::new(), OVERFLOW_DEMO_WIDTH, 10);
    let screen = driver.screen();
    assert!(
        driver.screen_contains("New File"),
        "leading button:\n{screen}"
    );
    assert!(
        !driver.screen_contains("»"),
        "Clip never shows the affordance:\n{screen}"
    );
}

/// `m` once (Clip → Wrap) makes the overflow buttons continue on
/// additional terminal rows instead of clipping — every button becomes
/// visible, just not all on the same row.
#[test]
fn toolbar_overflow_wrap_paints_buttons_on_additional_rows() {
    let mut driver = TuiDriver::new(ToolbarOverflowDemo::new(), OVERFLOW_DEMO_WIDTH, 10);
    driver.type_char('m');
    assert!(
        driver.screen_contains("Mode: Wrap"),
        "status line should confirm Wrap:\n{}",
        driver.screen()
    );

    let screen = driver.screen();
    assert!(driver.screen_contains("New File"), "{screen}");
    assert!(
        driver.screen_contains("Deploy"),
        "Deploy must still paint in Wrap mode, just on a later row:\n{screen}"
    );

    let new_file_y = driver
        .find_bounds("New File")
        .unwrap_or_else(|| panic!("New File must be visible:\n{screen}"))
        .y;
    let deploy_y = driver
        .find_bounds("Deploy")
        .unwrap_or_else(|| panic!("Deploy must be visible:\n{screen}"))
        .y;
    assert!(
        deploy_y > new_file_y,
        "Deploy should wrap onto a row below New File (new_file_y={new_file_y}, deploy_y={deploy_y})"
    );
}

/// `m` twice (Clip → Wrap → Menu) drops the lowest-priority buttons and
/// replaces them with a trailing `[ » ]` affordance; clicking it
/// hit-tests to `ToolbarHit::Overflow` and lists what was dropped.
#[test]
fn toolbar_overflow_menu_hit_tests_overflow_and_lists_dropped_items() {
    let mut driver = TuiDriver::new(ToolbarOverflowDemo::new(), OVERFLOW_DEMO_WIDTH, 10);
    driver.type_char('m');
    driver.type_char('m');
    assert!(
        driver.screen_contains("Mode: Menu"),
        "status line should confirm Menu:\n{}",
        driver.screen()
    );

    let screen = driver.screen();
    assert!(
        driver.screen_contains("»"),
        "Menu mode should show the overflow affordance once something is dropped:\n{screen}"
    );
    // "Build Project" is this demo's lowest-priority button — it should
    // have been dropped, not painted.
    assert!(
        !driver.screen_contains("Build Project"),
        "lowest-priority button should be dropped, not painted:\n{screen}"
    );
    // "Save" is this demo's highest-priority button among the ones that
    // don't fit — it survives.
    assert!(driver.screen_contains("Save"), "{screen}");

    let (ox, oy) = driver
        .find("»")
        .unwrap_or_else(|| panic!("overflow affordance must be visible:\n{screen}"));
    // `click` is a bare press with no release (see `DriverInput::click`'s
    // own doc); the demo's dispatch fires on `MouseUp`, so press and
    // release explicitly, same as `DriverInput::drag`'s down → up shape.
    driver.mouse_down(ox, oy);
    driver.mouse_up(ox, oy);

    assert!(
        driver.screen_contains("Overflowed:"),
        "clicking the affordance should report the dropped items:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("Build Project"),
        "the dropped item's label should appear in the report:\n{}",
        driver.screen()
    );
}

/// Pressing `f` rebuilds the group via `from_layout`, producing a
/// 3-pane mixed H/V tree (left | top-right / bottom-right).
///
/// Verifies that after pressing 'f':
/// - All three pane tab labels are visible on screen.
/// - The pane count shown in the status bar reflects 3 panes.
///
/// This is the primary smoke-test for `TabGroup::from_layout`.
#[test]
fn tab_group_f_key_switches_to_from_layout_3_pane() {
    let mut driver = TuiDriver::new(TabGroupDemo::new(), 120, 30);

    // Press 'f' to rebuild via from_layout.
    driver.type_char('f');

    let screen = driver.screen();

    // Pane 0 (left): active tab is "left.rs".
    assert!(
        screen.contains("left.rs"),
        "after 'f' the left pane tab 'left.rs' must be visible:\n{screen}"
    );
    // Pane 1 (top-right): active tab is "top.rs".
    assert!(
        screen.contains("top.rs"),
        "after 'f' the top-right pane tab 'top.rs' must be visible:\n{screen}"
    );
    // Pane 2 (bottom-right): active tab is "bottom.rs".
    assert!(
        screen.contains("bottom.rs"),
        "after 'f' the bottom-right pane tab 'bottom.rs' must be visible:\n{screen}"
    );
    // Status bar right segment shows "panes: 3" for the from_layout 3-pane tree.
    assert!(
        screen.contains("panes: 3"),
        "after 'f' the status bar should report 'panes: 3':\n{screen}"
    );
}

/// Pressing `f` then `r` resets the layout back to the default 2-pane split.
///
/// Verifies that after pressing 'f' followed by 'r':
/// - The original main.rs and Cargo.toml tabs are restored.
/// - The 3-pane from_layout tabs (left.rs, top.rs, bottom.rs) are gone.
/// - The pane count is back to 2.
///
/// This exercises the full from_layout → reset round-trip.
#[test]
fn tab_group_f_then_r_resets_to_default_layout() {
    let mut driver = TuiDriver::new(TabGroupDemo::new(), 120, 30);

    // Switch to the from_layout 3-pane tree.
    driver.type_char('f');
    assert!(
        driver.screen_contains("left.rs"),
        "prerequisite: 'f' must produce the from_layout layout:\n{}",
        driver.screen()
    );

    // Reset back to default.
    driver.type_char('r');

    let screen = driver.screen();

    // Default pane 0 tabs must be back.
    assert!(
        screen.contains("main.rs"),
        "after 'r' the default tab 'main.rs' must be visible:\n{screen}"
    );
    // Default pane 1 tab must be back.
    assert!(
        screen.contains("Cargo.toml"),
        "after 'r' the default tab 'Cargo.toml' must be visible:\n{screen}"
    );
    // The from_layout tabs should no longer be present.
    assert!(
        !screen.contains("left.rs"),
        "after 'r' the from_layout 'left.rs' tab must not be visible:\n{screen}"
    );
    // Pane count is back to 2.
    assert!(
        screen.contains("panes: 2"),
        "after 'r' the status bar should report 'panes: 2':\n{screen}"
    );
}

/// Before the fix, crossing `TAB_DRAG_THRESHOLD` during a `MouseMoved` event
/// panicked with "RefCell already borrowed":
/// `if let Some((sx, sy)) = *self.tab_drag_pending_pos.borrow()` held an
/// immutable `Ref` alive for the whole block, and the subsequent
/// `*self.tab_drag_pending_pos.borrow_mut() = None` inside that block tried
/// to create a mutable borrow of the same `RefCell`, which panics at runtime.
///
/// After the fix the pending position is copied into a local `let` binding
/// (dropping the `Ref` immediately), so the mutable borrow succeeds.
#[test]
fn tab_group_drag_start_does_not_panic() {
    let mut driver = TuiDriver::new(TabGroupDemo::new(), 120, 30);
    let before = driver.screen();
    let (x, y) = driver
        .find("main.rs")
        .unwrap_or_else(|| panic!("main.rs tab not found:\n{before}"));

    // MouseDown on the tab primes the drag (sets tab_drag_pending_pos).
    driver.mouse_down(x, y);
    assert!(!driver.exited(), "mouse_down should not cause exit");

    // MouseMove past TAB_DRAG_THRESHOLD promotes the pending drag to an
    // active drag. Before the fix this panicked; after it succeeds and
    // causes a redraw (status shows "tab drag start").
    driver.mouse_move(x + 3.0, y);
    assert!(
        !driver.exited(),
        "mouse_move into drag should not cause exit"
    );

    // MouseUp completes the drag cycle without further panic.
    driver.mouse_up(x + 3.0, y);
    assert!(!driver.exited(), "mouse_up should not cause exit");
}

/// The default two-pane layout's root divider lands on a half-cell
/// position at this driver width: `content width = 120`, divider
/// thickness 1 → `available = 119`, `ratio = 0.5` → `position = 59.5`,
/// which the split's cell paint lands on the truncated cell `59`. A press
/// on that painted cell must start the drag — the group hit-tests the
/// divider's snapped band, not the raw unsnapped `59.5` position — so
/// dragging from it resizes the divider.
#[test]
fn tab_group_divider_drag_starts_at_the_half_cell_divider_s_painted_cell() {
    let mut driver = TuiDriver::new(TabGroupDemo::new(), 120, 30);

    // Row 10 is inside the pane content area (below the row-0 tab strip,
    // above the row-29 status bar), clear of any glyph text.
    let divider_cell_x = 59.0;
    let y = 10.0;

    driver.mouse_down(divider_cell_x, y);
    driver.mouse_move(70.0, y);
    let after = driver.screen();
    assert!(
        after.contains("divider 0 resized"),
        "pressing the painted divider cell (59) must start a drag:\n{after}"
    );
    driver.mouse_up(70.0, y);
    assert_eq!(
        driver.styled_row(y as u16)[70].0,
        '│',
        "the divider paints where it was dropped:\n{}",
        driver.screen()
    );
}

/// A press in the body of a pane moves keyboard focus there, so Ctrl-W
/// closes that pane's active tab.
#[test]
fn tab_group_clicking_a_pane_body_focuses_it_for_ctrl_w() {
    let mut driver = TuiDriver::new(TabGroupDemo::new(), 120, 30);
    assert!(driver.screen_contains("focus: 0"), "{}", driver.screen());
    driver.click(90.0, 10.0);
    assert!(
        driver.screen_contains("focus: 1"),
        "a body press focuses the right pane:\n{}",
        driver.screen()
    );
    driver.ctrl_char('w');
    assert!(
        !driver.screen_contains("Cargo.toml"),
        "Ctrl-W closes the focused pane's tab:\n{}",
        driver.screen()
    );
    assert!(driver.screen_contains("main.rs"), "{}", driver.screen());
}

#[test]
fn palette_dual_mode_typing_in_input_mode_updates_query() {
    // Switch to Input mode, type a branch name, assert it appears in the
    // query row of the palette.
    let mut driver = TuiDriver::new(PaletteDualModeApp::new(), 100, 30);

    // Switch to Input mode.
    driver.press_named(NamedKey::Tab);
    let screen_before_typing = driver.screen();
    assert!(
        screen_before_typing.contains("[I]"),
        "must be in Input mode:\n{screen_before_typing}"
    );

    // Type a new branch name.
    for c in "my-feature".chars() {
        driver.type_char(c);
    }

    let screen = driver.screen();
    assert!(
        screen.contains("my-feature"),
        "typed text should appear in the query field:\n{screen}"
    );
}

// ─── ShellApp: ShellView keyboard activity-bar nav ───────────────────────────
//
// `ShellApp` uses `ShellView` (not the raw `ActivityBar` primitive directly).
// These tests verify that the new keyboard navigation API (`set_activity_keyboard_focused`,
// `activity_select_next/prev`, `activity_activate_selected`) is correctly wired
// through `ShellView::build_activity_bar()` → TUI backend → `UiEvent::ActivityBar`
// → `ShellApp::handle()` round-trip.

#[test]
fn shell_app_initial_screen_shows_hint() {
    let driver = TuiDriver::new(ShellAppEx::new(), 100, 30);
    let screen = driver.screen();
    // The default hint instructs the user to press Tab to focus the bar.
    assert!(
        driver.screen_contains("Tab") || driver.screen_contains("quit"),
        "initial screen should show keyboard hint:\n{screen}"
    );
    // No navigation hint yet.
    assert!(
        !driver.screen_contains("j/k"),
        "j/k hint must not appear before bar is focused:\n{screen}"
    );
}

#[test]
fn shell_app_tab_focuses_activity_bar() {
    // Pressing Tab must focus the activity bar: the status bar switches
    // from the default message to "Activity bar focused (…)".
    let mut driver = TuiDriver::new(ShellAppEx::new(), 100, 30);
    let before = driver.screen();

    driver.press_named(NamedKey::Tab);
    let after = driver.screen();

    assert_ne!(before, after, "Tab should change the screen");
    assert!(
        driver.screen_contains("Activity bar focused"),
        "after Tab the status should say 'Activity bar focused (…)':\n{}",
        driver.screen()
    );
    // j/k hint should appear now that the bar is focused.
    assert!(
        driver.screen_contains("j/k"),
        "j/k hint should appear while bar is focused:\n{}",
        driver.screen()
    );
}

#[test]
fn palette_dual_mode_escape_closes_picker() {
    let mut driver = TuiDriver::new(PaletteDualModeApp::new(), 100, 30);
    driver.press_named(NamedKey::Escape);
    let screen = driver.screen();
    // After Esc the picker is gone — no palette border glyphs visible.
    assert!(
        !driver.screen_contains("[L]") && !driver.screen_contains("[I]"),
        "mode badge should disappear after Escape:\n{screen}"
    );
}

#[test]
fn shell_app_j_moves_cursor_down() {
    // After Tab, typing 'j' moves the cursor from the first to the second
    // top panel. The status bar echoes the new cursor position.
    let mut driver = TuiDriver::new(ShellAppEx::new(), 100, 30);
    driver.press_named(NamedKey::Tab); // focus bar (cursor = 0: panel:explorer)
    let after_tab = driver.screen();

    driver.type_char('j'); // cursor moves to panel:search
    let after_j = driver.screen();

    assert_ne!(after_tab, after_j, "'j' should change the screen");
    assert!(
        driver.screen_contains("panel:search"),
        "after 'j' the status should mention panel:search:\n{}",
        driver.screen()
    );
}

#[test]
fn shell_app_k_moves_cursor_up() {
    // Move down twice then up once — cursor should land on the second item.
    let mut driver = TuiDriver::new(ShellAppEx::new(), 100, 30);
    driver.press_named(NamedKey::Tab);
    driver.type_char('j'); // cursor → panel:search
    driver.type_char('j'); // cursor → panel:git
    driver.type_char('k'); // cursor → panel:search
    assert!(
        driver.screen_contains("panel:search"),
        "after j j k cursor should be on panel:search:\n{}",
        driver.screen()
    );
}

#[test]
fn shell_app_enter_activates_and_dismisses_focus() {
    // Tab (focus) → j (move to panel:search) → Enter (activate).
    // After activation: focus is cleared and the active panel is panel:search.
    let mut driver = TuiDriver::new(ShellAppEx::new(), 100, 30);
    driver.press_named(NamedKey::Tab);
    driver.type_char('j'); // cursor → panel:search
    driver.press_named(NamedKey::Enter); // activate

    let screen = driver.screen();
    // Status bar should now show the panel that was activated.
    assert!(
        screen.contains("panel:search"),
        "after Enter the status should show the activated panel:\n{screen}"
    );
    // Navigation hint should be gone — bar is no longer focused.
    assert!(
        !screen.contains("j/k"),
        "j/k hint should disappear after activation:\n{screen}"
    );
}

#[test]
fn shell_app_esc_dismisses_without_activating() {
    // Tab (focus, cursor = panel:explorer already active) → Esc (dismiss).
    // Active panel must not change; focus hint must disappear.
    let mut driver = TuiDriver::new(ShellAppEx::new(), 100, 30);
    driver.press_named(NamedKey::Tab);
    driver.type_char('j'); // move so we know we'd switch if we activated
    driver.press_named(NamedKey::Escape);

    let screen = driver.screen();
    // Focus hint gone.
    assert!(
        !screen.contains("j/k"),
        "j/k hint should disappear after Esc:\n{screen}"
    );
    // Status bar should say focus was returned.
    assert!(
        screen.contains("Focus returned"),
        "after Esc status should say 'Focus returned to editor':\n{screen}"
    );
}

#[test]
fn shell_app_k_saturates_at_first_item() {
    // Pressing k at the top must not move past the first item (no panic,
    // cursor stays on the first panel). The status message updates to
    // mention the cursor position — still the first panel.
    let mut driver = TuiDriver::new(ShellAppEx::new(), 100, 30);
    driver.press_named(NamedKey::Tab); // cursor = 0 (panel:explorer)
    driver.type_char('k'); // should saturate — cursor still at panel:explorer

    // The cursor stayed on panel:explorer, not wrapped to the bottom.
    assert!(
        driver.screen_contains("panel:explorer"),
        "'k' at top should keep cursor on panel:explorer (saturates, not wraps):\n{}",
        driver.screen()
    );
    // Critically, we must NOT see panel:settings (the bottom item) since
    // saturation means k at position 0 stays at 0, not wraps to last item.
    // (This distinguishes saturate from wrap.)
    assert!(
        !driver.screen_contains("panel:settings"),
        "'k' at top must NOT wrap to the bottom item:\n{}",
        driver.screen()
    );
}

/// Pins the painted cells of three different `ActivityBar` rows — one
/// `is_active`, one keyboard-selected, one mouse-hovered — through
/// `tui::activity_bar`'s post-migration paint path
/// (`ActivityBar::to_toolbar_parts` → `tui::toolbar::draw_toolbar_with_rail_style`
/// → `ActivityBar::row_hits_from_toolbar_layout`). `ShellApp`'s bar sets
/// neither `active_accent` nor `selection_bg` (both `None`), so this
/// exercises the two fallbacks those `None`s force: the active row's own
/// foreground (not a fill, since no `active_bg`/`active_accent` is set)
/// and the keyboard-selected row's `Modifier::REVERSED` highlight (not an
/// explicit fill, since no `selection_bg` is set) — plus the hovered
/// row's lightened background, which has no fallback to begin with.
#[test]
fn shell_app_activity_bar_active_hovered_and_keyboard_selected_rows_paint_distinctly() {
    use quadraui::tui::testing::Modifier;

    let mut driver = TuiDriver::new(ShellAppEx::new(), 100, 30);

    // Explorer (row 0) is the default active panel — no interaction needed.
    let (ex, ey) = driver
        .find("E│")
        .unwrap_or_else(|| panic!("Explorer icon should be painted:\n{}", driver.screen()));
    let active_cell = driver
        .style_at(ex as u16, ey as u16)
        .expect("Explorer icon cell should be on screen");

    // Tab focuses the bar (cursor starts at Explorer); 'j' moves the
    // keyboard cursor to Search (row 1) without activating it, so Search
    // is keyboard-selected but not active.
    driver.press_named(NamedKey::Tab);
    driver.type_char('j');
    let (sx, sy) = driver
        .find("S│")
        .unwrap_or_else(|| panic!("Search icon should be painted:\n{}", driver.screen()));
    let selected_cell = driver
        .style_at(sx as u16, sy as u16)
        .expect("Search icon cell should be on screen");

    // Hover the mouse over Source Control (row 2) — distinct from both
    // the active row (0) and the keyboard-selected row (1) above.
    let (gx, gy) = driver.find("G│").unwrap_or_else(|| {
        panic!(
            "Source Control icon should be painted:\n{}",
            driver.screen()
        )
    });
    driver.mouse_move(gx, gy);
    driver.render();
    let hovered_cell = driver
        .style_at(gx as u16, gy as u16)
        .expect("Source Control icon cell should be on screen");

    // Baseline: Settings (bottom-pinned) has none of the three states.
    let (bx, by) = driver
        .find("*│")
        .unwrap_or_else(|| panic!("Settings icon should be painted:\n{}", driver.screen()));
    let resting_cell = driver
        .style_at(bx as u16, by as u16)
        .expect("Settings icon cell should be on screen");

    let screen = driver.screen();

    assert_ne!(
        active_cell.fg, resting_cell.fg,
        "the active row's icon should paint theme.foreground, distinct \
         from a resting row's theme.inactive_fg:\n{screen}"
    );
    assert_eq!(
        active_cell.bg, resting_cell.bg,
        "with no active_bg/active_accent set, the active row keeps the \
         plain bar background:\n{screen}"
    );

    assert!(
        selected_cell.modifiers.contains(Modifier::REVERSED),
        "with no selection_bg set, the keyboard-selected row should fall \
         back to Modifier::REVERSED:\n{screen}"
    );
    assert!(
        !resting_cell.modifiers.contains(Modifier::REVERSED),
        "a row with no keyboard selection must not carry REVERSED:\n{screen}"
    );
    assert_eq!(
        selected_cell.bg, resting_cell.bg,
        "with no selection_bg set, the keyboard-selected row's bg stays \
         plain (REVERSED does the visual work, not a bg change):\n{screen}"
    );

    assert_ne!(
        hovered_cell.bg, resting_cell.bg,
        "the hovered row should paint a lightened background, distinct \
         from a resting row's plain background:\n{screen}"
    );
    assert!(
        !hovered_cell.modifiers.contains(Modifier::REVERSED),
        "hover alone (no keyboard selection) must not carry REVERSED:\n{screen}"
    );
    assert_eq!(
        hovered_cell.fg, active_cell.fg,
        "hover, like is_active, paints theme.foreground rather than \
         theme.inactive_fg:\n{screen}"
    );
}

/// `Shift+Tab` is `ShellApp`'s *other* focus-region control (see the
/// module doc comment's "`Shift+Tab` cycle sidebar sections"), distinct
/// from the activity-bar `Tab` focus the tests above cover. Real
/// terminals/backends report Shift+Tab as the dedicated
/// `NamedKey::BackTab` keycode (not `Tab` plus a shift modifier) — this
/// raw `KeyPressed` event isn't intercepted by the Tab-focuses-activity-bar
/// special case (which matches only `NamedKey::Tab`) or by
/// `ShellView::handle_event` (no `BackTab` arm at all), so it falls through to
/// `Sidebar`'s own `NamedKey::BackTab` handling, which makes the previous
/// visible section active. `Sidebar::view` prefixes the active
/// section's title with `"▶ "` — the focus indicator this test follows
/// as it moves from one sidebar region to another.
#[test]
fn shell_app_shift_tab_moves_sidebar_focus_indicator_between_sections() {
    let mut driver = TuiDriver::new(ShellAppEx::new(), 100, 30);
    let before = driver.screen();
    assert!(
        driver.screen_contains("▶ PROJECT"),
        "the explorer sidebar starts with PROJECT as the active section:\n{before}"
    );
    assert!(
        !driver.screen_contains("▶ OPEN EDITORS"),
        "OPEN EDITORS should not carry the focus indicator yet:\n{before}"
    );

    driver.press_named(NamedKey::BackTab);
    let after = driver.screen();
    assert!(
        driver.screen_contains("▶ OPEN EDITORS"),
        "Shift+Tab should move the focus indicator to OPEN EDITORS:\n{after}"
    );
    assert!(
        !driver.screen_contains("▶ PROJECT"),
        "the focus indicator should leave PROJECT once it moves elsewhere:\n{after}"
    );
}

// ─── FullChromeDemo: CSD title-bar drag / maximize escape hatch ─────────────
//
// `FullChromeDemo` reserves a title-bar band and calls `Backend::begin_window_drag`
// / `Backend::toggle_window_maximize` methods on it. TUI has no window to drive,
// so both are documented no-ops (`false`) — these tests prove the call path runs
// cleanly end-to-end (paint → hit-test → `ShellApp::handle` → backend call →
// re-render) and falls back to the "no window" message, exactly as a headless
// backend should.

/// Left-`MouseDown` on the empty title bar calls `begin_window_drag`, which
/// must return `false` on `TuiBackend` (no window) and the demo must show
/// the "no window to drag" fallback message rather than crash or hang.
#[test]
fn full_chrome_title_bar_click_requests_window_drag() {
    let config = FullChromeDemo::config();
    let mut driver = driver_with_shell(FullChromeDemo::new(), config, 100, 30);

    let (x, y) = driver
        .find("TITLE BAR")
        .unwrap_or_else(|| panic!("title bar band should be painted:\n{}", driver.screen()));

    driver.click(x, y);
    assert!(
        driver.screen_contains("Title bar click (no window to drag)"),
        "clicking the empty title bar on TUI should call begin_window_drag(), get false back \
         (no window), and fall back to the plain-click message:\n{}",
        driver.screen()
    );
}

/// Double-click on the empty title bar calls `toggle_window_maximize`,
/// which must return `false` on `TuiBackend` (no window) and the demo must
/// show the "no window" fallback message.
#[test]
fn full_chrome_title_bar_double_click_requests_maximize_toggle() {
    let config = FullChromeDemo::config();
    let mut driver = driver_with_shell(FullChromeDemo::new(), config, 100, 30);

    let (x, y) = driver
        .find("TITLE BAR")
        .unwrap_or_else(|| panic!("title bar band should be painted:\n{}", driver.screen()));

    driver.dispatch(UiEvent::DoubleClick {
        widget: None,
        button: quadraui::MouseButton::Left,
        position: Point::new(x, y),
    });
    assert!(
        driver.screen_contains("Title bar double-click (no window)"),
        "double-clicking the empty title bar on TUI should call toggle_window_maximize(), get \
         false back (no window), and fall back to the no-window message:\n{}",
        driver.screen()
    );
}

// ─── FullChromeDemo: title-bar minimize/maximize/close button row ───────────
//
// `FullChromeDemo` paints a realistic CSD button row into the right side of
// the title bar via `StatusBarSegment::action_id`, tracked with the same
// `StatusBarInteraction` press/release pattern every other clickable status
// bar segment in this codebase uses. These tests prove clicks on the
// buttons are dispatched to the button (not the drag/maximize gesture on
// the empty part of the bar) and that each `action_id` routes to the right
// behaviour. A full press+release pair is required — `StatusBarInteraction`
// only fires `Clicked` on `MouseDown` + matching `MouseUp` on the same
// segment — so these use `mouse_down` + `mouse_up` rather than the
// single-event `click` helper the drag tests above use.

/// Clicking the maximize button calls `toggle_window_maximize` and must NOT
/// start a window drag.
#[test]
fn full_chrome_title_bar_maximize_button_toggles_via_click() {
    let config = FullChromeDemo::config();
    let mut driver = driver_with_shell(FullChromeDemo::new(), config, 100, 30);

    let (x, y) = driver
        .find("\u{25a1}")
        .unwrap_or_else(|| panic!("maximize button should be painted:\n{}", driver.screen()));

    driver.mouse_down(x, y);
    driver.mouse_up(x, y);
    assert!(
        driver.screen_contains("Maximize button (no window)"),
        "clicking the maximize button on TUI should call toggle_window_maximize(), get false \
         back (no window), and show the maximize-button message (not the empty-bar drag \
         message):\n{}",
        driver.screen()
    );
}

/// Clicking the minimize button routes to its own `action_id` — no backend
/// hook exists yet, so it just proves the click target and message are
/// wired up distinctly from the other two buttons.
#[test]
fn full_chrome_title_bar_minimize_button_shows_placeholder_message() {
    let config = FullChromeDemo::config();
    let mut driver = driver_with_shell(FullChromeDemo::new(), config, 100, 30);

    let (x, y) = driver
        .find("\u{2500}")
        .unwrap_or_else(|| panic!("minimize button should be painted:\n{}", driver.screen()));

    driver.mouse_down(x, y);
    driver.mouse_up(x, y);
    assert!(
        driver.screen_contains("Minimize button (no backend hook yet)"),
        "clicking the minimize button should show its own placeholder message:\n{}",
        driver.screen()
    );
}

/// Clicking the close button requests app exit (`Reaction::Exit`), same as
/// `q` / Escape.
#[test]
fn full_chrome_title_bar_close_button_exits() {
    let config = FullChromeDemo::config();
    let mut driver = driver_with_shell(FullChromeDemo::new(), config, 100, 30);

    let (x, y) = driver
        .find("\u{2715}")
        .unwrap_or_else(|| panic!("close button should be painted:\n{}", driver.screen()));

    driver.mouse_down(x, y);
    let reaction = driver.mouse_up(x, y);
    assert_eq!(
        reaction,
        Reaction::Exit,
        "releasing the mouse over the close button should request Reaction::Exit"
    );
    assert!(
        driver.exited(),
        "driver should latch `exited` after the close button is clicked"
    );
}

// ─── FullChromeDemo: runtime title-bar visibility toggle ───────────────────
//
// `ShellView::set_title_bar_visible` is the runtime counterpart to the
// construction-time `ShellConfig::with_title_bar` builder — see its doc
// comment in `compose/app_shell.rs` for the motivating vimcode case (a menu
// bar painted into the title-bar row that the app shows/hides at runtime).
// Unit tests alongside `ShellView::shell_layout()` already prove the layout math
// directly; these tests prove the `ctx.shell_mut()` integration point a
// `ShellApp` actually uses works end-to-end through the real
// `ShellAdapter`-rendered `ShellView` — the same precedent
// `appshell_demo_ctrl_b_toggles_the_real_rendered_sidebar` set for
// `toggle_sidebar()`.

/// `Ctrl+T` on `FullChromeDemo` (which reserves a title bar via
/// `with_title_bar` in `config()`) hides the real rendered title-bar band
/// and shows it again, round-tripping through
/// `ctx.shell_mut().set_title_bar_visible`.
#[test]
fn full_chrome_ctrl_t_hides_and_shows_the_real_rendered_title_bar() {
    let config = FullChromeDemo::config();
    let mut driver = driver_with_shell(FullChromeDemo::new(), config, 100, 30);

    // Title bar starts visible: `with_title_bar(1.5)` in `config()` reserves
    // the row, so the "TITLE BAR" label painted into `title_bar_bounds`
    // should be on the initial screen.
    assert!(
        driver.screen_contains("TITLE BAR"),
        "title bar should be visible on the initial screen:\n{}",
        driver.screen()
    );

    let reaction = driver.ctrl_char('t');
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "Ctrl+T toggling the real ShellView must redraw"
    );
    assert!(
        !driver.screen_contains("TITLE BAR"),
        "Ctrl+T must hide the title bar that ShellAdapter actually renders, \
         not a shadow copy:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("Title bar hidden (Ctrl+T via ctx.shell_mut())"),
        "status line should confirm the toggle went through ctx.shell_mut():\n{}",
        driver.screen()
    );

    // Toggling again brings it back — proves `ctx.shell_mut()` mutates the
    // same live instance `render_content` reads from on the next frame,
    // round-tripping the real state rather than a one-way flag, and that
    // the configured height (1.5 line-heights) survives the round trip.
    let reaction = driver.ctrl_char('t');
    assert_eq!(reaction, Reaction::Redraw);
    assert!(
        driver.screen_contains("TITLE BAR"),
        "a second Ctrl+T should show the title bar again:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("Title bar shown (Ctrl+T via ctx.shell_mut())"),
        "status line should confirm the second toggle:\n{}",
        driver.screen()
    );
}

/// Confirm the activity bar reclaims the title bar's row rather than leaving
/// it blank, through the *real* rendered path. Row 0 must switch from the
/// title bar's label to the activity bar's top icon once the title bar is
/// hidden — proving `ShellAdapter` re-paints from the freshly toggled
/// `has_title_bar`, not a stale cached offset.
#[test]
fn full_chrome_ctrl_t_hands_the_title_bar_row_to_the_activity_bar() {
    let config = FullChromeDemo::config();
    let mut driver = driver_with_shell(FullChromeDemo::new(), config, 100, 30);

    let visible_top_row = driver.screen().lines().next().unwrap().to_string();
    assert!(
        visible_top_row.contains("TITLE BAR"),
        "row 0 should be the title bar band while it's reserved:\n{visible_top_row}"
    );

    driver.ctrl_char('t');
    let hidden_top_row = driver.screen().lines().next().unwrap().to_string();
    assert!(
        !hidden_top_row.contains("TITLE BAR"),
        "row 0 should no longer show the title bar label once it's hidden:\n{hidden_top_row}"
    );
    assert!(
        hidden_top_row.contains('E'),
        "row 0 should now be the activity bar's top row (Explorer icon 'E'), \
         proving the activity bar reclaimed the row rather than it going \
         blank:\n{hidden_top_row}"
    );
}

// ─── FullChromeDemo: window-edge resize escape hatch ───────────────────────
//
// `FullChromeDemo` hit-tests `ShellContext::window_edge` on `MouseDown` and
// calls `Backend::begin_window_resize`, mirroring the drag/maximize pattern.
// TUI has no window to resize, so this must return `false` and the demo must
// show the "no window" fallback message. `MouseMoved` hints the resize cursor
// via `Backend::set_cursor`, which is also a documented no-op on TUI.

/// Left-`MouseDown` on the window's right border (away from the title bar
/// and any corner) calls `begin_window_resize(East)`, which must return
/// `false` on `TuiBackend` (no window) and the demo must show the
/// no-window fallback.
///
/// The *left* border isn't a usable equivalent here: `FullChromeDemo`'s
/// activity bar sits flush against column 0 and spans the full band
/// height, and `ShellView::handle_event` already claims the whole
/// `activity_bar_bounds` rect for panel-switching before `ShellApp::handle`
/// (and thus `window_edge`) ever sees the event — so West/NorthWest/
/// SouthWest resize is unreachable in this particular demo layout. That's
/// a property of an icon column starting at the literal window edge with
/// no reserved margin, not a bug in `window_edge` itself; East/South/
/// SouthEast (checked here and below) aren't shadowed by any shell-owned
/// region and exercise the same mechanism.
#[test]
fn full_chrome_right_edge_click_requests_window_resize() {
    let config = FullChromeDemo::config();
    let mut driver = driver_with_shell(FullChromeDemo::new(), config, 100, 30);

    // Right border = the last column, whatever the driver's width; mid
    // height sits well below the 2-row title bar and above the
    // bottom-panel resize grip regardless of the driver's height.
    let viewport = driver.backend().viewport();
    driver.click(viewport.width - 0.5, viewport.height / 2.0);
    assert!(
        driver.screen_contains("Edge resize (no window) (East)"),
        "clicking the right border should call begin_window_resize(East), \
         get false back (no window), and show the edge-resize fallback \
         message:\n{}",
        driver.screen()
    );
}

/// Left-`MouseDown` on the bottom-right corner calls
/// `begin_window_resize(SouthEast)`, same no-window fallback as above.
#[test]
fn full_chrome_bottom_right_corner_click_requests_window_resize() {
    let config = FullChromeDemo::config();
    let mut driver = driver_with_shell(FullChromeDemo::new(), config, 100, 30);

    // The last valid cell of the driver's grid — the bottom-right corner,
    // nowhere near the title bar — whatever the driver's dimensions.
    let viewport = driver.backend().viewport();
    driver.click(viewport.width - 0.5, viewport.height - 0.5);
    assert!(
        driver.screen_contains("Edge resize (no window) (SouthEast)"),
        "clicking the bottom-right corner should call \
         begin_window_resize(SouthEast), get false back (no window), and \
         show the edge-resize fallback message:\n{}",
        driver.screen()
    );
}

/// Regression guard for the priority decision documented in
/// `FullChromeDemo::handle`: the title bar band owns the *entire* top edge
/// (including its corners), same as native GTK `HeaderBar` CSD having no
/// top-edge resize handle. A click at the top-left corner — which falls
/// within both `in_title_bar` and `window_edge`'s margin — must still
/// resolve to the title-bar-drag gesture, not edge-resize.
#[test]
fn full_chrome_title_bar_wins_over_window_edge_at_top_corner() {
    let config = FullChromeDemo::config();
    let mut driver = driver_with_shell(FullChromeDemo::new(), config, 100, 30);

    driver.click(0.0, 0.0);
    assert!(
        driver.screen_contains("Title bar click (no window to drag)"),
        "a MouseDown at the top-left corner overlaps both the title bar \
         and the window-edge margin; the title bar must win:\n{}",
        driver.screen()
    );
    assert!(
        !driver.screen_contains("Edge resize"),
        "the top corner must not be reported as an edge-resize request \
         while a title bar owns that band:\n{}",
        driver.screen()
    );
}

/// `MouseMoved` over a window edge calls `Backend::set_cursor` with a
/// resize hint. `TuiBackend` has no OS pointer to change, so this just
/// proves the call path runs end-to-end without crashing or hanging —
/// there's no headless way to observe the (nonexistent) TUI cursor glyph.
#[test]
fn full_chrome_mouse_moved_over_edge_does_not_crash() {
    let config = FullChromeDemo::config();
    let mut driver = driver_with_shell(FullChromeDemo::new(), config, 100, 30);
    let viewport = driver.backend().viewport();

    // Hover with no button held (a plain move, not a drag) over the right
    // border, then back over plain main-content — both must return
    // `Continue` (a cursor hint never triggers a repaint) and leave the
    // rest of the screen exactly as it was.
    let reaction = driver.dispatch(UiEvent::MouseMoved {
        position: Point::new(viewport.width - 0.5, viewport.height / 2.0),
        buttons: ButtonMask::default(),
    });
    assert_eq!(
        reaction,
        Reaction::Continue,
        "hovering a window edge should only hint the cursor, never redraw"
    );
    // The full initial status line is longer than the visible
    // main-content width and gets clipped — check a prefix that's
    // guaranteed to survive the clip rather than the full string.
    assert!(
        driver.screen_contains("drag edges"),
        "the status line should be unaffected by a hover-only cursor hint:\n{}",
        driver.screen()
    );

    let reaction = driver.dispatch(UiEvent::MouseMoved {
        position: Point::new(viewport.width / 2.0, viewport.height / 2.0),
        buttons: ButtonMask::default(),
    });
    assert_eq!(
        reaction,
        Reaction::Continue,
        "hovering plain main content (not an edge) should also just return Continue"
    );
}

/// The real, live, untested chrome-slot `MouseDown` branches are bottom panel
/// and command line — each updates `last_event`, which `render_content` always
/// repaints into `main_content_bounds`, so a mis-routed hit-test would leave
/// the wrong message on screen.
#[test]
fn full_chrome_bottom_panel_and_command_line_clicks_update_status_line() {
    let config = FullChromeDemo::config();
    let mut driver = driver_with_shell(FullChromeDemo::new(), config, 100, 30);

    let (x, y) = driver
        .find("drag top edge to resize")
        .unwrap_or_else(|| panic!("bottom panel label not painted:\n{}", driver.screen()));
    driver.click(x, y);
    assert!(
        driver.screen_contains("Bottom panel click"),
        "clicking inside the bottom panel body should route through \
         ctx.in_bottom_panel and update the status line:\n{}",
        driver.screen()
    );

    let (x, y) = driver
        .find(":command-line-slot")
        .unwrap_or_else(|| panic!("command line slot not painted:\n{}", driver.screen()));
    driver.click(x, y);
    assert!(
        driver.screen_contains("Command line click"),
        "clicking the command line row should route through \
         ctx.in_command_line and update the status line:\n{}",
        driver.screen()
    );
}

// ─── ShellMenuDemo: modal-over-chrome MouseDown routing ─────────────────────
//
// `ShellMenuDemo` opens an `AppMenu` dropdown whose bar spans the full
// viewport width, so the dropdown sits directly over the activity bar strip.
// Before the fix, `ShellAdapter::handle` ran `ShellView::handle_event` first, which
// hit-tested `MouseDown` purely by screen position and swallowed any click
// whose x fell inside the activity bar's width, even though the event was
// tagged for the open modal.

/// Clicking a dropdown item whose x lands inside the activity bar's width
/// must still activate it — the regression this issue is about. Before the
/// fix this click was silently swallowed by `ShellView`'s chrome hit-test
/// and the app never saw it.
#[test]
fn shell_menu_dropdown_item_over_activity_bar_activates() {
    let config = ShellMenuDemo::config();
    let mut driver = driver_with_shell(ShellMenuDemo::new(), config, 100, 30);

    // Open the "File" menu.
    let (file_x, file_y) = driver
        .find("File")
        .unwrap_or_else(|| panic!("File menu label should be painted:\n{}", driver.screen()));
    driver.click(file_x, file_y);
    assert!(
        driver.screen_contains("New File"),
        "clicking File should open its dropdown:\n{}",
        driver.screen()
    );

    // The dropdown must actually overlap the activity bar for this test to
    // be meaningful — confirm the "New File" item's left edge is inside the
    // activity bar's 3-line-height-wide strip before clicking it.
    let (item_x, item_y) = driver
        .find("New File")
        .expect("New File item should be painted after opening the dropdown");
    assert!(
        item_x < 3.0,
        "test setup bug: the dropdown item must overlap the activity bar \
         (x < 3) to reproduce #411, but it painted at x={item_x}:\n{}",
        driver.screen()
    );

    // Click at the item's own painted position — already confirmed above
    // (`item_x < 3.0`) to land inside the activity bar strip.
    driver.click(item_x, item_y);
    assert!(
        driver.screen_contains("activated: new"),
        "clicking the dropdown item over the activity bar should activate it \
         (routed to the app, not swallowed by shell chrome):\n{}",
        driver.screen()
    );
    assert!(
        !driver.screen_contains("New File"),
        "the dropdown should have closed after activation:\n{}",
        driver.screen()
    );
}

/// With no dropdown open, a click inside the activity bar strip must still
/// behave as a normal chrome click (toggle/switch panels) — the fix must not
/// turn off chrome hit-testing unconditionally, only when a modal is actually
/// open under the cursor. Locates the click target instead of guessing a row:
/// search for `"E │"` — the Explorer icon glyph followed by padding and the
/// activity bar's right-edge separator column, which only the activity bar's
/// renderer paints, so the sequence unambiguously locates the Explorer row.
#[test]
fn shell_menu_activity_bar_click_still_switches_panel_when_no_modal_open() {
    let mut driver = driver_with_shell(ShellMenuDemo::new(), ShellMenuDemo::config(), 100, 30);

    let (x, y) = driver.find("E │").unwrap_or_else(|| {
        panic!(
            "Explorer's activity-bar row (icon + separator) should be painted:\n{}",
            driver.screen()
        )
    });
    driver.click(x, y);

    assert!(
        driver.screen_contains("Sidebar hidden"),
        "clicking the active panel's activity-bar row with no modal open \
         should still be handled by shell chrome \
         (ShellEvent::SidebarHidden):\n{}",
        driver.screen()
    );
}

/// The divider's own absolute center this frame, found from the shell's
/// painted record rather than any guessed/hardcoded screen coordinate —
/// mirrors `widget_contract_shell_view.rs`'s `region_center` helper.
fn shell_divider_center() -> (f32, f32) {
    quadraui::primitive::painted_sub_center(
        &quadraui::WidgetId::new("app-shell"),
        quadraui::ShellRegion::Divider.sub_target(),
    )
    .expect("the sidebar/main-content divider should be painted")
}

/// Clicking a "View" dropdown item exactly on the sidebar/main-content
/// divider's own column must still activate it — the regression this
/// issue is about. Before the fix (or for a region the fix missed) this
/// click is silently swallowed by `ShellView`'s divider drag-start and
/// the app never sees it; the item stays open and nothing is reported.
#[test]
fn shell_menu_dropdown_item_over_divider_activates() {
    let mut driver = driver_with_shell(ShellMenuDemo::new(), ShellMenuDemo::config(), 100, 30);

    let (view_x, view_y) = driver
        .find("View")
        .unwrap_or_else(|| panic!("View menu label should be painted:\n{}", driver.screen()));
    driver.click(view_x, view_y);
    assert!(
        driver.screen_contains("Toggle Sidebar"),
        "clicking View should open its dropdown:\n{}",
        driver.screen()
    );

    let item = driver.find_bounds("Toggle Sidebar").unwrap_or_else(|| {
        panic!("Toggle Sidebar item should be painted after opening the dropdown")
    });
    let (divider_x, _) = shell_divider_center();
    assert!(
        divider_x >= item.x && divider_x < item.x + item.width,
        "test setup bug: the dropdown item must span the divider's own \
         column (x={divider_x}) to reproduce the regression, but the item \
         painted at x={}..{}:\n{}",
        item.x,
        item.x + item.width,
        driver.screen()
    );

    // Click at the divider's own column, on the item's painted row —
    // already confirmed above to land inside the open dropdown.
    driver.click(divider_x, item.y + item.height / 2.0);
    assert!(
        driver.screen_contains("activated: toggle-sidebar"),
        "clicking the dropdown item over the divider should activate it \
         (routed to the app, not claimed by the divider's drag-start):\n{}",
        driver.screen()
    );
    assert!(
        !driver.screen_contains("Toggle Sidebar"),
        "the dropdown should have closed after activation:\n{}",
        driver.screen()
    );
    assert!(
        !driver.screen_contains("Sidebar resized"),
        "the click must activate the item, not start a divider drag:\n{}",
        driver.screen()
    );
}

/// The same regression, with a painted context menu instead of an
/// `AppMenu` dropdown: right-clicking opens a one-item context menu
/// anchored left of the divider, wide enough to span it. Clicking the
/// item at the divider's own column must activate it, not start a
/// divider drag.
#[test]
fn shell_menu_context_menu_item_over_divider_activates() {
    let mut driver = driver_with_shell(ShellMenuDemo::new(), ShellMenuDemo::config(), 100, 30);

    let (divider_x, divider_y) = shell_divider_center();
    // Anchor well left of the divider, inside the sidebar, so the
    // context menu's own width (driven by its item label) carries its
    // right edge past the divider's column.
    driver.right_click(divider_x - 10.0, divider_y);
    assert!(
        driver.screen_contains("Context Item Over Divider"),
        "right-clicking should open the context menu:\n{}",
        driver.screen()
    );

    let item = driver
        .find_bounds("Context Item Over Divider")
        .unwrap_or_else(|| panic!("context menu item should be painted"));
    assert!(
        divider_x >= item.x && divider_x < item.x + item.width,
        "test setup bug: the context menu item must span the divider's own \
         column (x={divider_x}), but it painted at x={}..{}:\n{}",
        item.x,
        item.x + item.width,
        driver.screen()
    );

    driver.click(divider_x, item.y + item.height / 2.0);
    assert!(
        driver.screen_contains("activated: ctx-item"),
        "clicking the context menu item over the divider should activate \
         it (routed to the app, not claimed by the divider's drag-start):\n{}",
        driver.screen()
    );
    assert!(
        !driver.screen_contains("Context Item Over Divider"),
        "the context menu should have closed after activation:\n{}",
        driver.screen()
    );
    assert!(
        !driver.screen_contains("Sidebar resized"),
        "the click must activate the item, not start a divider drag:\n{}",
        driver.screen()
    );
}

/// With no overlay open at all, a press-drag-release on the divider must
/// still resize the sidebar — the fix must only skip the divider's own
/// hit test while something is actually painted over it, not turn off
/// dragging unconditionally.
#[test]
fn shell_menu_divider_still_drags_with_no_overlay_open() {
    let mut driver = driver_with_shell(ShellMenuDemo::new(), ShellMenuDemo::config(), 100, 30);

    let (divider_x, divider_y) = shell_divider_center();
    driver.drag(divider_x, divider_y, divider_x + 10.0, divider_y);

    assert!(
        driver.screen_contains("Sidebar resized"),
        "dragging the divider with nothing open over it must still resize \
         the sidebar:\n{}",
        driver.screen()
    );
}

// ─── DataTableApp: pinned footer/summary row ────────────────────────────────
//
// `DataTableApp` sorts by Name ascending by default, so alphabetically
// "api-gateway-..." is the first row and "worker-batch-..." is the
// last. The table's `min_total_width` is 80 columns, so the driver
// uses a wide-enough viewport (100) to keep the Restarts column (and
// its footer total) on-screen without horizontal scrolling.

#[test]
fn data_table_initial_screen_shows_footer_totals() {
    let driver = TuiDriver::new(DataTableApp::new(), 100, 20);
    let screen = driver.screen();
    assert!(
        driver.screen_contains("20 pods"),
        "footer should show the pod count total:\n{screen}"
    );
    assert!(
        driver.screen_contains("22"),
        "footer should show the summed restarts total:\n{screen}"
    );
    assert!(
        driver.screen_contains("api-gateway"),
        "alphabetically-first pod row should be visible initially:\n{screen}"
    );
}

/// `Status`' column header carries a muted `detail` ("enum"), painted
/// after the title with a space between, in a different (dimmer)
/// foreground and never bold — the TUI half of `Column::detail`'s
/// contract (`native_surface_paint::paint_header` is the pixel-backend
/// half).
#[test]
fn data_table_header_detail_paints_muted_after_the_title() {
    use quadraui::tui::testing::Modifier;

    let driver = TuiDriver::new(DataTableApp::new(), 100, 20);
    let screen = driver.screen();
    assert!(
        driver.screen_contains("Status enum"),
        "header should show the title and its detail, space-separated:\n{screen}"
    );

    let (title_x, title_y) = driver
        .find("Status")
        .unwrap_or_else(|| panic!("'Status' header should paint:\n{screen}"));
    let (detail_x, detail_y) = driver
        .find("enum")
        .unwrap_or_else(|| panic!("'enum' detail should paint:\n{screen}"));

    let title_style = driver
        .style_at(title_x as u16, title_y as u16)
        .expect("title cell should be on screen");
    let detail_style = driver
        .style_at(detail_x as u16, detail_y as u16)
        .expect("detail cell should be on screen");

    assert!(
        title_style.modifiers.contains(Modifier::BOLD),
        "the header title paints bold, as before"
    );
    assert!(
        !detail_style.modifiers.contains(Modifier::BOLD),
        "the muted detail must not paint bold like the title"
    );
    assert_ne!(
        title_style.fg, detail_style.fg,
        "the detail's muted foreground must differ from the title's"
    );
}

#[test]
fn data_table_small_plugin_panel_paints_header_above_body_rows() {
    // Mirrors a consumer embedding `DataTable` in a short results/plugin
    // panel (e.g. a SQL-results grid docked below an editor) rather than
    // a full-screen view: wide enough to stay clear of `min_total_width`
    // so no column is horizontally scrolled off, but only a handful of
    // rows tall. The header row must still be the very first painted
    // line, above every body row, regardless of how short the panel is.
    let driver = TuiDriver::new(DataTableApp::new(), 90, 7);
    let screen = driver.screen();

    let header = screen.lines().next().expect("header row");
    assert!(
        header.contains("Name"),
        "header row must paint the Name column title in a narrow panel:\n{screen}"
    );
    assert!(
        header.contains("Status"),
        "header row must paint the Status column title in a narrow panel:\n{screen}"
    );

    let (_, header_y) = driver
        .find("Name")
        .unwrap_or_else(|| panic!("Name header not painted:\n{screen}"));
    let (_, row_y) = driver
        .find("api-gateway")
        .unwrap_or_else(|| panic!("first body row not painted:\n{screen}"));
    assert!(
        header_y < row_y,
        "header row must paint above the first body row, got header_y={header_y}, row_y={row_y}:\n{screen}"
    );
}

#[test]
fn data_table_footer_stays_pinned_while_body_scrolls() {
    // A short viewport (12 rows) with 20 pods forces scrolling.
    let mut driver = TuiDriver::new(DataTableApp::new(), 100, 12);
    let before = driver.screen();
    assert!(
        driver.screen_contains("20 pods"),
        "footer should be visible before scrolling:\n{before}"
    );
    assert!(
        driver.screen_contains("api-gateway"),
        "alphabetically-first pod should be visible before scrolling:\n{before}"
    );

    // Jump selection to the last row — `ensure_visible` scrolls the
    // body so the footer's pinned position is genuinely exercised.
    driver.press_named(NamedKey::End);

    let after = driver.screen();
    assert_ne!(
        before, after,
        "scrolling to the end should change the screen"
    );
    assert!(
        !after.contains("api-gateway"),
        "first pod should have scrolled out of view:\n{after}"
    );
    assert!(
        after.contains("worker-batch"),
        "alphabetically-last pod should now be visible:\n{after}"
    );
    assert!(
        after.contains("20 pods") && after.contains("22"),
        "footer totals must stay pinned regardless of scroll_offset:\n{after}"
    );
}

#[test]
fn data_table_footer_click_does_not_change_selection() {
    let mut driver = TuiDriver::new(DataTableApp::new(), 100, 12);
    driver.press_named(NamedKey::End); // select + scroll to the last row
    let before = driver.screen();
    assert!(
        before.contains("row 20 / 20"),
        "status bar should report the last row selected:\n{before}"
    );

    let (x, y) = driver
        .find("pods")
        .unwrap_or_else(|| panic!("footer 'pods' label not painted:\n{before}"));
    driver.click(x, y);

    let after = driver.screen();
    assert!(
        after.contains("row 20 / 20"),
        "clicking the pinned footer must not change row selection \
         (footer is excluded from hit-testing as a row):\n{after}"
    );
}

#[test]
fn data_table_f_key_toggles_footer_off() {
    let mut driver = TuiDriver::new(DataTableApp::new(), 100, 20);
    assert!(driver.screen_contains("20 pods"));

    driver.type_char('f');
    let after = driver.screen();
    assert!(
        !after.contains("20 pods"),
        "'f' should hide the footer (regression guard for footer: None):\n{after}"
    );

    driver.type_char('f');
    assert!(
        driver.screen_contains("20 pods"),
        "'f' should toggle the footer back on"
    );
}

// / `DataTable::bordered`: with the border on, the engine's focus
/// ring must land on the frame, not the header/first-column/last-row
/// content it used to paint over. `'b'` toggles it; this only checks the
/// paint shape (top-left corner glyph, header inset one cell in) — the
/// focus-ring-never-overwrites-content guarantee itself is covered by
/// `tui::data_table::tests::focus_ring_over_bordered_table_never_overwrites_content`.
#[test]
fn data_table_b_key_toggles_the_border_and_insets_the_header() {
    let mut driver = TuiDriver::new(DataTableApp::new(), 100, 20);
    let before = driver.screen();
    assert!(
        before.starts_with("Name"),
        "header starts flush at the top-left corner before 'b':\n{before}"
    );
    let (before_x, before_y) = driver.find("Name").expect("header title before 'b'");
    assert_eq!(
        (before_x, before_y),
        (0.5, 0.5),
        "the header title anchors at the unbordered top-left corner"
    );

    driver.type_char('b');
    let after = driver.screen();
    assert!(
        after.starts_with('╭'),
        "'b' should draw a rounded top-left border corner:\n{after}"
    );
    let header_row = after.lines().nth(1).expect("header row");
    assert!(
        header_row.starts_with('│') && header_row.contains("Name"),
        "bordered header must inset the column title behind the left border, not paint flush at x=0:\n{after}"
    );
    let (after_x, after_y) = driver.find("Name").expect("header title after 'b'");
    assert_eq!(
        (after_x, after_y),
        (1.5, 1.5),
        "the 1-cell border inset must shift the header title's anchor by exactly \
         (1, 1), tracking whatever layout the example paints rather than a \
         hardcoded line/column"
    );

    driver.type_char('b');
    let restored = driver.screen();
    assert!(
        restored.starts_with("Name"),
        "'b' should toggle the border back off:\n{restored}"
    );
}

/// `DataTable::cell_padding_x`: `'p'` cycles it through `0 → 2 → 4 → 0`
/// surface-native units — terminal cells on TUI — and the header title
/// (left-aligned column 0) must shift right by exactly that many cells
/// each step, never bleeding into the padding strip it reserves.
#[test]
fn data_table_p_key_pads_header_and_body_cells() {
    let mut driver = TuiDriver::new(DataTableApp::new(), 100, 20);
    let (x0, y0) = driver.find("Name").expect("header title before 'p'");
    assert_eq!((x0, y0), (0.5, 0.5), "flush left before any padding");

    driver.type_char('p');
    let (x1, _) = driver.find("Name").expect("header title after one 'p'");
    assert_eq!(
        x1,
        x0 + 2.0,
        "a 2-cell padding shifts the title right by 2 cells"
    );

    driver.type_char('p');
    let (x2, _) = driver.find("Name").expect("header title after two 'p's");
    assert_eq!(
        x2,
        x0 + 4.0,
        "a 4-cell padding shifts the title right by 4 cells"
    );

    driver.type_char('p');
    let (x3, _) = driver.find("Name").expect("header title after three 'p's");
    assert_eq!(x3, x0, "'p' cycles back to no padding");
}

/// `PageDown`/`PageUp` are the keyboard equivalent of
/// clicking above/below the scrollbar thumb (a full-page jump) — before
/// this fix the finest keyboard granularity was `j`/`k` (one row) with no
/// page-sized step at all. Uses the table's own `visible_rows` (not a
/// hardcoded row count) so the expected landing row can't drift from
/// whatever the real layout resolves.
#[test]
fn data_table_page_down_and_page_up_move_selection_by_a_full_page() {
    let mut driver = TuiDriver::new(DataTableApp::new(), 100, 12);
    assert!(
        driver.screen_contains("row 1 / 20"),
        "starts on the first row:\n{}",
        driver.screen()
    );
    let vis = driver.app().table_layout(driver.backend()).visible_rows;
    assert!(
        vis > 1 && vis < 20,
        "test assumes a short-enough viewport that the table overflows: visible_rows={vis}"
    );

    driver.press_named(NamedKey::PageDown);
    let expected_row = format!("row {} / 20", vis + 1);
    assert!(
        driver.screen_contains(&expected_row),
        "PageDown from row 1 should land on row {} (visible_rows={vis}), a full page beyond \
         where a single 'j' would land:\n{}",
        vis + 1,
        driver.screen()
    );

    driver.press_named(NamedKey::PageUp);
    assert!(
        driver.screen_contains("row 1 / 20"),
        "PageUp should return to row 1, the exact mirror of the PageDown above:\n{}",
        driver.screen()
    );
}

// ─── DataTableApp: body clipping, separators, resize direction ─────────────
//
// A tall-enough viewport (26 rows) fits all 20 pod rows + header + the
// 2-row pinned footer band + the 1-row status bar with no scrolling, so
// these tests don't have to scroll to reach any particular row first.

#[test]
fn data_table_wide_middle_column_does_not_corrupt_neighbouring_columns() {
    // Defect 1 regression: "Status" (column index 1, a *middle* column —
    // not last) holds a value far wider than its resolved Flex(1.5)
    // share. Before the fix this interleaved into Age/Restarts instead
    // of clipping at its own column boundary, corrupting their rendered
    // values (the exact "precisi0n" / "abil…" symptom from the issue).
    let driver = TuiDriver::new(DataTableApp::new(), 100, 26);
    let screen = driver.screen();
    assert!(
        driver.screen_contains("grafana"),
        "wide-status pod row should be visible:\n{screen}"
    );

    let (_, y) = driver
        .find("grafana-5f4c8d")
        .unwrap_or_else(|| panic!("grafana row not painted:\n{screen}"));
    let row = screen
        .lines()
        .nth(y as usize)
        .unwrap_or_else(|| panic!("row {y} missing from screen:\n{screen}"));

    assert!(
        row.contains("1h"),
        "Age column must survive intact next to the over-long Status cell: {row:?}"
    );
    assert!(
        row.contains("14"),
        "Restarts column must survive intact next to the over-long Status cell: {row:?}"
    );
    assert!(
        row.contains('…'),
        "the over-long Status cell should be truncated with an ellipsis, not a hard cut: {row:?}"
    );
    assert!(
        !row.contains("ImagePullBackOff waiting for registry retry backoff window"),
        "the full over-long value must not render past its own column: {row:?}"
    );
}

#[test]
fn data_table_body_rows_show_column_separators_aligned_with_header() {
    // Body rows previously drew no separator at all, so adjacent cells
    // butted directly together.
    let driver = TuiDriver::new(DataTableApp::new(), 100, 26);
    let screen = driver.screen();

    fn sep_positions(line: &str) -> Vec<usize> {
        // Char-cell index, not byte offset — a header cell can carry a
        // multi-byte sort-arrow suffix that a body cell never has, which
        // would desync a byte-based comparison even though the cells
        // line up on screen.
        line.chars()
            .enumerate()
            .filter(|&(_, c)| c == '│')
            .map(|(i, _)| i)
            .collect()
    }

    let mut lines = screen.lines();
    let header = lines.next().expect("header row");
    let header_seps = sep_positions(header);
    assert_eq!(
        header_seps.len(),
        3,
        "header should have 3 separators (4 columns): {header:?}"
    );

    let body_row = lines.next().expect("first body row");
    let body_seps = sep_positions(body_row);
    assert_eq!(
        body_seps, header_seps,
        "body row separators should sit at the same columns as the header's:\n\
         header: {header:?}\nbody:   {body_row:?}"
    );
}

#[test]
fn data_table_divider_before_last_column_resizes_in_drag_direction() {
    // Defect 3, the literal reported symptom: dragging the divider
    // immediately before the last column (Age | Restarts) must widen
    // Age when dragged right and narrow it when dragged left — the same
    // direction as every other divider, never inverted. `Age` is
    // Flex-declared and directly precedes the last column (`Restarts`),
    // the exact shape that reproduced "resizes backward".
    let mut driver = TuiDriver::new(DataTableApp::new(), 100, 26);

    let before = driver.app().resolved_column_widths(driver.backend())[2];

    // Age's natural resolved width is well under the app's own 4.0 resize
    // floor, so the deltas below are chosen generously enough that both the
    // widen *and* the narrow target land clear of that floor — otherwise both
    // drags would clamp to the same 4.0. Kept small so `Restarts` (last) with
    // 6.0 units of room above its own 4.0 floor stays on-screen and reachable
    // for both drags before the table overflows into h-scroll.
    let layout = driver.app().table_layout(driver.backend());
    let age = layout.columns[2];
    // The `│` separator — and the TUI divider grab zone — is Age's own
    // last painted cell: its right edge rounded to the cell grid, minus one.
    let divider_x = (age.x + age.width).round() - 1.0;
    let divider_y = 0.5;
    driver.drag(divider_x, divider_y, divider_x + 3.0, divider_y);

    let widened = driver.app().resolved_column_widths(driver.backend())[2];
    assert!(
        widened > before,
        "dragging the divider before the last column right should widen it: \
         before={before}, after={widened}"
    );

    // Age's right edge (= Restarts' left edge) moved with the widen
    // above, so this divider's x must be re-read from the *current*
    // layout, not the `divider_x` captured before the first drag. The
    // widen moved the separator 3 cells away from the first drag's
    // down-click, outside `DOUBLE_CLICK_RADIUS` (1.5), so this second
    // `mouse_down` starts a fresh resize drag rather than folding into a
    // synthetic `DoubleClick`.
    let layout2 = driver.app().table_layout(driver.backend());
    let age2 = layout2.columns[2];
    let divider_x2 = (age2.x + age2.width).round() - 1.0;
    assert!(
        (divider_x2 - divider_x).abs() > 1.5,
        "the widened separator must sit outside the double-click radius of the first down-click"
    );
    driver.drag(divider_x2, divider_y, divider_x2 - 5.0, divider_y);

    let narrowed = driver.app().resolved_column_widths(driver.backend())[2];
    assert!(
        narrowed < widened,
        "dragging the divider before the last column left should narrow it: \
         before={widened}, after={narrowed}"
    );
}

// ─── DataTableApp: horizontally-scrolled click routing ─────────────────────
//
// `DataTableApp` sets `min_total_width = 80` cells, so a viewport narrower
// than that lays the columns out wider than the visible area and `h_scroll`
// becomes genuinely drivable. Before the fix, the renderer subtracted
// `h_scroll` when painting but `DataTableLayout::hit_test` did not add it
// back, so every click resolved against the *unscrolled* column geometry —
// the defect that was latent in coord-tui's Audit table, where a header click
// sorted whichever column happened to sit at that x before scrolling.

/// Which column title carries the sort indicator, read off the painted
/// header row. The status bar's `sort:` segment is the more direct
/// signal but does not fit in the narrow viewport these tests need to
/// force horizontal scrolling in the first place, so the header's own
/// `▲`/`▼` suffix is the observable.
fn sorted_header(screen: &str) -> Option<&'static str> {
    let header = screen.lines().next()?;
    ["Name", "Status", "Age", "Restarts"]
        .into_iter()
        .find(|title| {
            header.contains(&format!("{title} ▲")) || header.contains(&format!("{title} ▼"))
        })
}

/// With the table scrolled horizontally, clicking a painted header must sort
/// *that* column — not the one that used to occupy those cells at `h_scroll == 0`.
#[test]
fn data_table_h_scrolled_header_click_sorts_the_column_under_the_cursor() {
    let mut driver = TuiDriver::new(DataTableApp::new(), 50, 26);
    assert_eq!(
        sorted_header(&driver.screen()),
        Some("Name"),
        "app starts sorted by Name:\n{}",
        driver.screen()
    );

    // Scroll right far enough that "Status" no longer sits over the cells
    // "Name" occupied at rest.
    let unscrolled_status_x = driver
        .find("Status")
        .unwrap_or_else(|| panic!("Status header not painted:\n{}", driver.screen()))
        .0;
    for _ in 0..6 {
        driver.type_char('L');
    }
    let screen = driver.screen();
    let (status_x, status_y) = driver
        .find("Status")
        .unwrap_or_else(|| panic!("Status header not painted after scrolling:\n{screen}"));
    assert_eq!(
        status_y, 0.5,
        "Status should be on the header row:\n{screen}"
    );
    assert!(
        status_x < unscrolled_status_x - 1.0,
        "'L' should have scrolled the Status header left (was {unscrolled_status_x}, \
         now {status_x}):\n{screen}"
    );

    // Click a few cells into the title, clear of the preceding column's
    // ±3-cell divider grab zone.
    driver.click(status_x + 4.0, status_y);

    let after = driver.screen();
    assert_eq!(
        sorted_header(&after),
        Some("Status"),
        "clicking the painted 'Status' header while h-scrolled must sort Status, and must \
         not sort whichever column occupied those cells before scrolling (the \
         claude-coordinator#1853 mis-routing):\n{after}"
    );
}

/// `h_scroll == 0` routing is untouched: the same header click sorts the
/// same column it always did.
#[test]
fn data_table_unscrolled_header_click_still_sorts_that_column() {
    let mut driver = TuiDriver::new(DataTableApp::new(), 50, 26);
    let (x, y) = driver
        .find("Status")
        .unwrap_or_else(|| panic!("Status header not painted:\n{}", driver.screen()));
    driver.click(x + 4.0, y);
    let after = driver.screen();
    assert_eq!(
        sorted_header(&after),
        Some("Status"),
        "unscrolled header click must keep routing to the column under the cursor:\n{after}"
    );
}

/// A body click while h-scrolled still selects the row under the cursor
/// — the vertical axis is orthogonal to `h_scroll` and must not shift.
#[test]
fn data_table_h_scrolled_body_click_selects_the_row_under_the_cursor() {
    let mut driver = TuiDriver::new(DataTableApp::new(), 50, 26);
    for _ in 0..6 {
        driver.type_char('L');
    }
    let screen = driver.screen();
    // "Running" is a Status-column value; at this scroll offset it is
    // painted well left of where it sits at rest.
    let (x, y) = driver
        .find("Running")
        .unwrap_or_else(|| panic!("no Running row painted while scrolled:\n{screen}"));
    driver.click(x, y);
    let after = driver.screen();
    let expected_row = y as usize; // header occupies row 0, body starts at 1
    assert!(
        after.contains(&format!("row {expected_row} / 20")),
        "a body click while h-scrolled should select the row it landed on \
         (expected row {expected_row}):\n{after}"
    );
}

// ─── DataTableEditingApp: keyboard-triggered inline cell edit ──────────────
//
// `DataTableEditingApp` seeds `DataTable::editing` itself in answer to
// `CellEditRequested`, the same `CellGrid::editing` request/seed handshake:
// F2 at the keyboard cursor requests an edit, typing edits the buffer,
// Enter/Tab commit it into the table's own rows, Escape cancels.

#[test]
fn data_table_editing_f2_edits_and_enter_commits_the_cell() {
    let mut driver = TuiDriver::new(DataTableEditingApp::new(), 40, 8);
    let (x, y) = driver
        .find("Ada")
        .unwrap_or_else(|| panic!("Ada Lovelace row not painted:\n{}", driver.screen()));
    driver.click(x, y);

    driver.press_named(NamedKey::F(2));
    assert!(
        driver.screen_contains("editing"),
        "the status bar should say an edit is in progress once F2 seeds it:\n{}",
        driver.screen()
    );

    driver.type_char('!');
    driver.press_named(NamedKey::Enter);

    let after = driver.screen();
    assert!(
        after.contains("!Ada Lovelace"),
        "Enter should commit the edited text (typed at the seeded caret, \
         byte offset 0) into the cell:\n{after}"
    );
    assert!(
        after.contains("committed"),
        "the status bar should confirm the commit:\n{after}"
    );
}

#[test]
fn data_table_editing_escape_cancels_leaving_the_cell_unchanged() {
    let mut driver = TuiDriver::new(DataTableEditingApp::new(), 40, 8);
    let (x, y) = driver
        .find("Ada")
        .unwrap_or_else(|| panic!("Ada Lovelace row not painted:\n{}", driver.screen()));
    driver.click(x, y);
    driver.press_named(NamedKey::F(2));
    driver.type_char('!');

    driver.press_named(NamedKey::Escape);

    let after = driver.screen();
    assert!(
        after.contains("Ada Lovelace") && !after.contains("!Ada"),
        "Escape should cancel the edit, leaving the cell's text untouched:\n{after}"
    );
    assert!(
        after.contains("cancelled"),
        "the status bar should confirm the cancel:\n{after}"
    );
}

// ─── HelpLayerDemo: context-sensitive help registry + cheatsheet ───────────
//
// `HelpLayerDemo` implements `ShellApp` with two panels, each registered with
// distinct notes + actions via `HelpRegistry`. `?` opens a cheatsheet for the
// *active* panel; `p` opens a command palette populated from the same
// registered actions. These tests prove the acceptance bar: registered help
// renders via `?`, the palette lists the same actions, and the palette query
// matches on description text as well as label.

/// `?` opens the cheatsheet for the default active panel (Explorer) and
/// renders its registered notes and actions — including the accelerator
/// column, which only the "Actions" section carries.
#[test]
fn help_layer_demo_question_mark_opens_cheatsheet_for_active_panel() {
    let config = HelpLayerDemo::config();
    let mut driver = driver_with_shell(HelpLayerDemo::new(), config, 100, 30);

    assert!(
        driver.screen_contains("?=help"),
        "initial hint should mention the ? trigger:\n{}",
        driver.screen()
    );

    let reaction = driver.type_char('?');
    assert_eq!(reaction, Reaction::Redraw, "? should open the cheatsheet");

    let screen = driver.screen();
    assert!(
        screen.contains("Help — Explorer"),
        "cheatsheet title should name the active panel:\n{screen}"
    );
    assert!(
        screen.contains("File has unsaved changes"),
        "cheatsheet should render the active panel's registered notes:\n{screen}"
    );
    assert!(
        screen.contains("New File") && screen.contains("Ctrl+N"),
        "cheatsheet should render the active panel's registered actions \
         with their accelerator:\n{screen}"
    );
}

/// The cheatsheet card's title — drawn inline in the top border row,
/// `tui::dialog`'s own " {title} " convention — sits two cells to the
/// right of the content area's own left edge (the "Reference" section
/// header, which paints flush against `body_bounds.x`): one cell for the
/// border column itself, one more for the leading space in " {title} ".
#[test]
fn help_layer_demo_cheatsheet_title_keeps_leading_inset() {
    let config = HelpLayerDemo::config();
    let mut driver = driver_with_shell(HelpLayerDemo::new(), config, 100, 30);

    driver.type_char('?');

    let (title_x, _) = driver
        .find("Help — Explorer")
        .unwrap_or_else(|| panic!("cheatsheet title not found:\n{}", driver.screen()));
    let (reference_x, _) = driver.find("Reference").unwrap_or_else(|| {
        panic!(
            "cheatsheet reference-section header not found:\n{}",
            driver.screen()
        )
    });

    assert_eq!(
        title_x,
        reference_x + 2.0,
        "title should sit exactly two cells right of the content area's \
         own left edge, not flush against it"
    );
}

/// `Escape` closes an open cheatsheet without quitting the demo, and the
/// entries it was showing disappear from the screen.
#[test]
fn help_layer_demo_escape_closes_cheatsheet() {
    let config = HelpLayerDemo::config();
    let mut driver = driver_with_shell(HelpLayerDemo::new(), config, 100, 30);

    driver.type_char('?');
    assert!(driver.screen_contains("Help — Explorer"));

    let reaction = driver.press_named(NamedKey::Escape);
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "Escape while the cheatsheet is open should close it, not quit"
    );
    assert!(!driver.exited(), "Escape must not quit the demo");
    assert!(
        !driver.screen_contains("New File"),
        "closing the cheatsheet should remove its content from the screen:\n{}",
        driver.screen()
    );
}

/// Switching the active panel changes which panel's help `?` shows next.
/// The "context-sensitive" help reflects the currently active panel.
#[test]
fn help_layer_demo_switching_panel_changes_cheatsheet_content() {
    let config = HelpLayerDemo::config();
    let mut driver = driver_with_shell(HelpLayerDemo::new(), config, 100, 30);

    driver.press_named(NamedKey::Tab);
    driver.type_char('j'); // explorer -> git
    let reaction = driver.press_named(NamedKey::Enter);
    assert_eq!(reaction, Reaction::Redraw);
    assert!(
        driver.screen_contains("Panel: panel:git"),
        "activating the cursor item should switch to the git panel:\n{}",
        driver.screen()
    );

    driver.type_char('?');
    let screen = driver.screen();
    assert!(
        screen.contains("Help — Source Control"),
        "cheatsheet title should follow the newly active panel:\n{screen}"
    );
    assert!(
        screen.contains("Commit") && screen.contains("Ctrl+Enter"),
        "cheatsheet should show the git panel's own registered actions:\n{screen}"
    );
    assert!(
        !screen.contains("New File"),
        "cheatsheet must not leak the previous panel's actions:\n{screen}"
    );
}

/// `p` opens a command palette listing the active panel's registered
/// actions — same data the cheatsheet renders, fed through
/// `help_actions_to_palette_items`.
#[test]
fn help_layer_demo_p_opens_command_palette_with_registered_actions() {
    let config = HelpLayerDemo::config();
    let mut driver = driver_with_shell(HelpLayerDemo::new(), config, 100, 30);

    let reaction = driver.type_char('p');
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "p should open the command palette"
    );

    let screen = driver.screen();
    assert!(
        screen.contains("Commands"),
        "palette should render its title:\n{screen}"
    );
    assert!(
        screen.contains("New File") && screen.contains("Ctrl+N"),
        "palette should list the registered action's label and accelerator:\n{screen}"
    );
    assert!(
        screen.contains("Reveal in Finder"),
        "palette should list every registered action for the active panel:\n{screen}"
    );
}

/// Typing a query that matches only an action's *description* (not its
/// label) still surfaces that action and filters out the rest — proving
/// the palette integration is searchable by description, not just label.
#[test]
fn help_layer_demo_palette_query_matches_description_not_label() {
    let config = HelpLayerDemo::config();
    let mut driver = driver_with_shell(HelpLayerDemo::new(), config, 100, 30);

    driver.type_char('p');
    assert!(driver.screen_contains("New File"));

    // "disk" appears only in "Reveal in Finder"'s description ("Show the
    // selected file on disk"), never in either action's label.
    for c in "disk".chars() {
        driver.type_char(c);
    }

    let screen = driver.screen();
    assert!(
        screen.contains("Reveal in Finder"),
        "query matching only the description should still surface that action:\n{screen}"
    );
    assert!(
        !screen.contains("New File"),
        "query matching neither the label nor description should filter the action out:\n{screen}"
    );
}

/// A panel with no registered help still lets `?` open a visible cheatsheet
/// and `Escape` still closes it. An open `HelpOverlay` with no `ViewHelp`
/// still paints a card and still accepts input to dismiss the modal —
/// without this, an unregistered panel would appear frozen.
#[test]
fn help_layer_demo_no_registered_help_still_dismisses_via_escape() {
    let config = HelpLayerDemo::config();
    let mut driver = driver_with_shell(HelpLayerDemo::new(), config, 100, 30);

    // Explorer -> Source Control -> Settings (no help registered).
    driver.press_named(NamedKey::Tab);
    driver.type_char('j');
    driver.type_char('j');
    let reaction = driver.press_named(NamedKey::Enter);
    assert_eq!(reaction, Reaction::Redraw);
    assert!(
        driver.screen_contains("Panel: panel:settings"),
        "activating the cursor item twice should switch to the settings panel:\n{}",
        driver.screen()
    );

    let reaction = driver.type_char('?');
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "? should still open the cheatsheet even with no registered help"
    );
    let screen = driver.screen();
    assert!(
        screen.contains("No help available"),
        "cheatsheet should show a visible fallback instead of rendering nothing:\n{screen}"
    );

    let reaction = driver.press_named(NamedKey::Escape);
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "Escape should close the cheatsheet even though no help was registered"
    );
    assert!(!driver.exited(), "Escape must not quit the demo");
    assert!(
        !driver.screen_contains("No help available"),
        "closing the cheatsheet should remove the fallback message:\n{}",
        driver.screen()
    );

    // And the app must not be left swallowing keys forever: a normal key
    // now falls through to the app instead of being consumed by a
    // still-open (but invisible) overlay.
    let reaction = driver.type_char('q');
    assert_eq!(
        reaction,
        Reaction::Exit,
        "q should quit normally once the overlay is closed"
    );
}

// ─── SplitApp: draggable single divider ────────────────────────────────────

/// Dragging `SplitApp`'s single divider must move it and shrink the pane
/// it moves towards — `SplitApp::handle`'s `MouseMoved` arm recomputes
/// `ratio` straight from the cursor's absolute x each move (clamped to
/// [0.05, 0.95]), and the status bar's `ratio: {:.0}%` segment mirrors
/// that field every frame. Tracking the divider glyph's own painted
/// column (rather than reading `SplitApp.ratio` directly, which has no
/// public accessor) is what makes this a real paint round-trip: a drag
/// handler that updated `ratio` but never affected `draw_primitive`'s
/// layout — or vice versa — would fail this, not just a hand-inspected
/// field.
///
/// Clicks land on `find_bounds("│")`'s left edge, not its center like
/// most tests in this file: an 80-wide area with a 1-cell divider gives
/// `available = 79`, so a 0.5 ratio places the divider at the half-cell
/// position `39.5`. The split's cell paint puts the glyph at the
/// truncated cell `39`, and the click target
/// (`SplitLayout::divider_hit_bounds()`) is snapped to that same cell —
/// `[39.0, 40.0)` — so either the left edge (`39.0`, used here) or the
/// center (`39.5`) resolves to `Divider`. The left edge is kept as the
/// click point because it is robust to either float->cell convention
/// (truncation or rounding), not because it's the only one that works
/// today.
#[test]
fn split_dragging_divider_moves_it_and_updates_ratio() {
    let mut driver = TuiDriver::new(SplitApp::new(), 80, 24);
    assert!(
        driver.screen_contains("ratio: 50% (H)"),
        "starts centered 50/50:\n{}",
        driver.screen()
    );

    let before = driver
        .find_bounds("│")
        .unwrap_or_else(|| panic!("divider not painted:\n{}", driver.screen()));
    let (dx, dy) = (before.x, before.y + before.height / 2.0);

    driver.drag(dx, dy, dx - 20.0, dy);

    let after = driver.find_bounds("│").unwrap_or_else(|| {
        panic!(
            "divider should still be painted after drag:\n{}",
            driver.screen()
        )
    });
    assert!(
        after.x < before.x - 15.0,
        "dragging the divider 20 cols left should move it left by roughly that much \
         (shrinking the first pane's width by the same amount): before={}, after={}",
        before.x,
        after.x
    );
    assert!(
        !driver.screen_contains("ratio: 50% (H)"),
        "status bar ratio should move away from 50% after the drag:\n{}",
        driver.screen()
    );
}

/// `[`/`]` are the keyboard equivalent of dragging the
/// divider — the mouse-only drag above had no key path at all before this
/// fix. Also moves the painted divider (not just the status text), so a
/// key handler that updated `ratio` without affecting layout would fail
/// this the same way a broken drag handler fails the test above.
#[test]
fn split_bracket_keys_resize_the_divider_with_no_mouse_step() {
    let mut driver = TuiDriver::new(SplitApp::new(), 80, 24);
    assert!(driver.screen_contains("ratio: 50% (H)"));
    let before = driver
        .find_bounds("│")
        .unwrap_or_else(|| panic!("divider not painted:\n{}", driver.screen()));

    driver.type_char(']');
    driver.type_char(']');
    assert!(
        driver.screen_contains("ratio: 60% (H)"),
        "two ']' presses should grow the ratio by 5% each, no mouse step involved:\n{}",
        driver.screen()
    );
    let after = driver
        .find_bounds("│")
        .unwrap_or_else(|| panic!("divider not painted after resize:\n{}", driver.screen()));
    assert!(
        after.x > before.x,
        "']' should move the painted divider right (growing the first pane): before={}, after={}",
        before.x,
        after.x
    );

    driver.type_char('[');
    driver.type_char('[');
    driver.type_char('[');
    driver.type_char('[');
    assert!(
        driver.screen_contains("ratio: 40% (H)"),
        "four '[' presses from 60% should land on 40%:\n{}",
        driver.screen()
    );
}

// ─── SplitTreeApp: N-way nested split via DragTarget::SplitDivider ─────────
//
// Tree shape: Split(Horizontal, Split(Vertical, a, b), c) — split_index 0
// is the root (outer, side-by-side) divider painted as `│`; split_index 1
// is the nested (stacked) divider painted as `─`, only inside the left
// column. Exercises hit-test → DragState::begin → dispatch_mouse_drag →
// UiEvent::SplitDividerDragged → SplitTree::set_ratio_at_index.

#[test]
fn split_tree_initial_screen_paints_all_leaves_and_status() {
    let driver = TuiDriver::new(SplitTreeApp::new(), 80, 24);
    let screen = driver.screen();
    assert!(
        screen.contains(" a "),
        "leaf a should be painted:\n{screen}"
    );
    assert!(
        screen.contains(" b "),
        "leaf b should be painted:\n{screen}"
    );
    assert!(
        screen.contains(" c "),
        "leaf c should be painted:\n{screen}"
    );
    assert!(
        screen.contains("3 leaves, 2 dividers"),
        "status bar should report the tree shape:\n{screen}"
    );
    assert_eq!(driver.app().tree().ratio_at_index(0), Some(0.5));
    assert_eq!(driver.app().tree().ratio_at_index(1), Some(0.5));
}

#[test]
fn split_tree_dragging_outer_divider_updates_root_ratio_only() {
    let mut driver = TuiDriver::new(SplitTreeApp::new(), 80, 24);

    // The root split is Horizontal (side-by-side) -> painted as a
    // vertical `│` line. It's the only Horizontal split in this tree,
    // so it's the only `│` on screen.
    let (dx, dy) = driver
        .find("│")
        .unwrap_or_else(|| panic!("outer divider not painted:\n{}", driver.screen()));

    driver.drag(dx, dy, dx - 20.0, dy);

    let root_ratio = driver
        .app()
        .tree()
        .ratio_at_index(0)
        .expect("root split still present after drag");
    assert!(
        root_ratio < 0.4,
        "dragging the outer divider 20 cols left should shrink ratio_at_index(0) well below 0.5, got {root_ratio}"
    );
    assert_eq!(
        driver.app().tree().ratio_at_index(1),
        Some(0.5),
        "dragging the outer divider must not touch the nested split's ratio"
    );
}

#[test]
fn split_tree_dragging_inner_divider_updates_nested_ratio_only() {
    let mut driver = TuiDriver::new(SplitTreeApp::new(), 80, 24);

    // The nested split is Vertical (stacked) -> painted as a
    // horizontal `─` line, only within the left column.
    let (dx, dy) = driver
        .find("─")
        .unwrap_or_else(|| panic!("inner divider not painted:\n{}", driver.screen()));

    driver.drag(dx, dy, dx, dy - 5.0);

    let nested_ratio = driver
        .app()
        .tree()
        .ratio_at_index(1)
        .expect("nested split still present after drag");
    assert!(
        nested_ratio < 0.4,
        "dragging the inner divider up should shrink ratio_at_index(1) well below 0.5, got {nested_ratio}"
    );
    assert_eq!(
        driver.app().tree().ratio_at_index(0),
        Some(0.5),
        "dragging the inner divider must not touch the root split's ratio"
    );
}

#[test]
fn split_tree_r_resets_ratios_after_drag() {
    let mut driver = TuiDriver::new(SplitTreeApp::new(), 80, 24);
    let (dx, dy) = driver
        .find("│")
        .unwrap_or_else(|| panic!("outer divider not painted:\n{}", driver.screen()));
    driver.drag(dx, dy, dx - 20.0, dy);
    assert_ne!(driver.app().tree().ratio_at_index(0), Some(0.5));

    let reaction = driver.type_char('r');
    assert_eq!(reaction, Reaction::Redraw, "r should reset and redraw");
    assert_eq!(driver.app().tree().ratio_at_index(0), Some(0.5));
    assert_eq!(driver.app().tree().ratio_at_index(1), Some(0.5));
}

#[test]
fn split_tree_q_exits() {
    let mut driver = TuiDriver::new(SplitTreeApp::new(), 80, 24);
    let reaction = driver.type_char('q');
    assert_eq!(reaction, Reaction::Exit);
    assert!(driver.exited());
}

// ─── ModalFocusDemo: FocusTree modal trapping + fallback-on-disappear ──────
//
// `ModalFocusDemo` owns a `FocusTree` directly (no `AppLogic::tab_stops`,
// no `AppLogic::frame_tree`) — see its module doc. These are the
// acceptance tests #2899's own "Acceptance" section names for "modal
// trap" and "fallback-on-disappear", driven end to end through a real
// running app rather than only against a hand-built list in
// `quadraui::focus`'s own unit tests.

fn modal_focus_driver() -> TuiDriver<ModalFocusDemo> {
    TuiDriver::new(ModalFocusDemo::new(), 60, 10)
}

#[test]
fn modal_focus_demo_tab_cycles_through_the_three_rows_and_wraps() {
    let mut driver = modal_focus_driver();
    driver.press_named(NamedKey::Tab);
    assert!(
        driver.screen_contains("focus: Alpha"),
        "{}",
        driver.screen()
    );
    driver.press_named(NamedKey::Tab);
    assert!(
        driver.screen_contains("focus: Bravo"),
        "{}",
        driver.screen()
    );
    driver.press_named(NamedKey::Tab);
    assert!(
        driver.screen_contains("focus: Charlie"),
        "{}",
        driver.screen()
    );
    driver.press_named(NamedKey::Tab);
    assert!(
        driver.screen_contains("focus: Alpha"),
        "Tab wraps from the last row back to the first:\n{}",
        driver.screen()
    );
}

/// The "modal trap" acceptance scenario: once the confirm dialog is
/// open, Tab must never escape to a base-layer row even though those
/// rows' own stops are still present in the same `FocusTree` — only
/// `FocusTree::restrict`'s containment filter against the dialog's
/// `ModalStack` bounds keeps cycling confined to its two buttons.
#[test]
fn modal_focus_demo_opening_the_dialog_traps_tab_cycling_to_its_own_buttons() {
    let mut driver = modal_focus_driver();

    // A dialog opening takes focus itself.
    driver.type_char('m');
    assert!(
        driver.screen_contains("focus: Cancel"),
        "opening the dialog moves focus into it:\n{}",
        driver.screen()
    );

    driver.press_named(NamedKey::Tab);
    assert!(driver.screen_contains("focus: OK"), "{}", driver.screen());

    driver.press_named(NamedKey::Tab);
    assert!(
        driver.screen_contains("focus: Cancel"),
        "Tab wraps between the dialog's own two buttons:\n{}",
        driver.screen()
    );

    // More Tabs than there are base rows: if trapping ever lapsed and
    // let cycling fall through to the base layer, one of these would
    // show a row's name instead of bouncing between the two buttons.
    for _ in 0..5 {
        driver.press_named(NamedKey::Tab);
        assert!(
            driver.screen_contains("focus: Cancel") || driver.screen_contains("focus: OK"),
            "Tab escaped the open dialog to a base-layer row:\n{}",
            driver.screen()
        );
    }
}

#[test]
fn modal_focus_demo_closing_the_dialog_restores_row_cycling() {
    let mut driver = modal_focus_driver();
    driver.type_char('m');
    assert!(
        driver.screen_contains("focus: Cancel"),
        "{}",
        driver.screen()
    );

    driver.press_named(NamedKey::Enter);
    assert!(
        !driver.screen_contains("[ Cancel ]"),
        "the dialog's own chrome should be gone once it's closed:\n{}",
        driver.screen()
    );

    driver.press_named(NamedKey::Tab);
    assert!(
        driver.screen_contains("focus: Alpha"),
        "Tab reaches the base rows again once the trap is lifted:\n{}",
        driver.screen()
    );
}

/// The "fallback-on-disappear" acceptance scenario: deleting the
/// focused row removes its stop from the next `FocusTree::sync_tab_order`
/// call along with it, so focus falls back to "nothing" — the
/// documented contract — rather than a dangling address pointing at a
/// row that no longer exists.
#[test]
fn modal_focus_demo_deleting_the_focused_row_falls_back_to_no_focus() {
    let mut driver = modal_focus_driver();
    driver.press_named(NamedKey::Tab);
    assert!(
        driver.screen_contains("focus: Alpha"),
        "{}",
        driver.screen()
    );

    driver.type_char('d');
    assert!(
        driver.screen_contains("focus: none"),
        "the focused row's stop vanished, so focus falls back to none \
         rather than a dangling address:\n{}",
        driver.screen()
    );
    assert!(
        !driver.screen_contains("Alpha"),
        "the deleted row's own text should no longer be painted:\n{}",
        driver.screen()
    );

    // Recovery: Tab from "nothing focused" still lands on the first
    // remaining row rather than getting stuck.
    driver.press_named(NamedKey::Tab);
    assert!(
        driver.screen_contains("focus: Bravo"),
        "{}",
        driver.screen()
    );
}

// ─── ModalOcclusionDemo: modal click-through guard ─────────────────────────
//
// `ModalOcclusionDemo` is the fixture behind
// `tests/conformance/scenarios/modal/dialog.blocks_click_through.scn.json`.
// It has no `if dialog_open` guard anywhere in its own
// `handle` — occlusion is entirely quadraui's `ModalStack` + `dispatch_click`
// tagging a `MouseDown` that lands inside the topmost modal's bounds with
// that modal's `WidgetId`. These tests exercise the same behaviour the
// conformance scenario asserts, but through the driver directly (CLAUDE.md's
// per-example Tier-1 obligation, independent of the Tier-4 conformance
// suite).

/// Initial paint: rows, the "Open dialog" row, and the starting status bar
/// text are all painted; no dialog is visible yet.
#[test]
fn modal_occlusion_initial_screen_paints_rows_and_open_button() {
    let driver = TuiDriver::new(ModalOcclusionDemo::new(), 100, 30);
    let screen = driver.screen();
    assert!(
        driver.screen_contains("pod-00"),
        "first row should be painted:\n{screen}"
    );
    assert!(
        driver.screen_contains("Open dialog"),
        "'Open dialog' row should be painted:\n{screen}"
    );
    assert!(
        driver.screen_contains("selected: nothing"),
        "status bar should start with no selection:\n{screen}"
    );
    assert!(
        !driver.screen_contains("Confirm delete"),
        "dialog should not be open initially:\n{screen}"
    );
}

/// Clicking a row (no dialog open) selects it — the base-layer click path.
#[test]
fn modal_occlusion_row_click_selects_row() {
    let mut driver = TuiDriver::new(ModalOcclusionDemo::new(), 100, 30);
    let (x, y) = driver
        .find("pod-03")
        .unwrap_or_else(|| panic!("'pod-03' row should be painted:\n{}", driver.screen()));
    driver.click(x, y);
    assert!(
        driver.screen_contains("selected: pod-03"),
        "clicking a row should select it:\n{}",
        driver.screen()
    );
}

/// Clicking "Open dialog" opens the centred confirm dialog.
#[test]
fn modal_occlusion_open_button_opens_dialog() {
    let mut driver = TuiDriver::new(ModalOcclusionDemo::new(), 100, 30);
    let (x, y) = driver
        .find("Open dialog")
        .unwrap_or_else(|| panic!("'Open dialog' row should be painted:\n{}", driver.screen()));
    driver.click(x, y);
    assert!(
        driver.screen_contains("Confirm delete"),
        "clicking 'Open dialog' should open the dialog:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("Really delete?"),
        "dialog body text should be painted:\n{}",
        driver.screen()
    );
}

/// Clicking the dialog's own body text — which sits directly over a row
/// in the middle of the list — must be tagged with the dialog's id and must
/// NOT reach the row underneath. A click fall-through selects the covered row.
#[test]
fn modal_occlusion_dialog_body_click_does_not_fall_through() {
    let mut driver = TuiDriver::new(ModalOcclusionDemo::new(), 100, 30);

    // Select a row first so a fall-through would be visible as a change.
    let (rx, ry) = driver
        .find("pod-03")
        .unwrap_or_else(|| panic!("'pod-03' row should be painted:\n{}", driver.screen()));
    driver.click(rx, ry);
    assert!(driver.screen_contains("selected: pod-03"));

    let (ox, oy) = driver
        .find("Open dialog")
        .unwrap_or_else(|| panic!("'Open dialog' row should be painted:\n{}", driver.screen()));
    driver.click(ox, oy);
    assert!(driver.screen_contains("Confirm delete"));

    let (bx, by) = driver
        .find("Really delete?")
        .unwrap_or_else(|| panic!("dialog body text should be painted:\n{}", driver.screen()));
    driver.click(bx, by);

    assert!(
        driver.screen_contains("selected: pod-03"),
        "clicking the dialog's own body text must not change the selection \
         underneath it:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("Confirm delete"),
        "clicking the dialog body (not a button) must not close it:\n{}",
        driver.screen()
    );
}

/// Clicking "Cancel" closes the dialog; the base layer is live again
/// afterwards (proves the earlier block was the modal, not a dead row
/// list).
#[test]
fn modal_occlusion_cancel_closes_dialog_and_base_layer_recovers() {
    let mut driver = TuiDriver::new(ModalOcclusionDemo::new(), 100, 30);

    let (ox, oy) = driver
        .find("Open dialog")
        .unwrap_or_else(|| panic!("'Open dialog' row should be painted:\n{}", driver.screen()));
    driver.click(ox, oy);
    assert!(driver.screen_contains("Confirm delete"));

    let (cx, cy) = driver
        .find("Cancel")
        .unwrap_or_else(|| panic!("'Cancel' button should be painted:\n{}", driver.screen()));
    driver.click(cx, cy);
    assert!(
        !driver.screen_contains("Confirm delete"),
        "clicking Cancel should close the dialog:\n{}",
        driver.screen()
    );

    let (rx, ry) = driver
        .find("pod-12")
        .unwrap_or_else(|| panic!("'pod-12' row should be painted:\n{}", driver.screen()));
    driver.click(rx, ry);
    assert!(
        driver.screen_contains("selected: pod-12"),
        "with the dialog closed, row clicks should reach the base layer again:\n{}",
        driver.screen()
    );
}

/// Esc closes an open dialog without exiting the app; Esc again (no dialog
/// open) exits.
#[test]
fn modal_occlusion_esc_closes_dialog_then_exits() {
    let mut driver = TuiDriver::new(ModalOcclusionDemo::new(), 100, 30);

    let (ox, oy) = driver
        .find("Open dialog")
        .unwrap_or_else(|| panic!("'Open dialog' row should be painted:\n{}", driver.screen()));
    driver.click(ox, oy);
    assert!(driver.screen_contains("Confirm delete"));

    let reaction = driver.press_named(NamedKey::Escape);
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "Esc should close the dialog, not exit"
    );
    assert!(!driver.exited());
    assert!(!driver.screen_contains("Confirm delete"));

    let reaction = driver.press_named(NamedKey::Escape);
    assert_eq!(
        reaction,
        Reaction::Exit,
        "Esc with no dialog open should exit"
    );
    assert!(driver.exited());
}

/// `q` exits regardless of dialog state.
#[test]
fn modal_occlusion_q_exits() {
    let mut driver = TuiDriver::new(ModalOcclusionDemo::new(), 100, 30);
    let reaction = driver.type_char('q');
    assert_eq!(reaction, Reaction::Exit);
    assert!(driver.exited());
}

/// Opening the dialog dims the viewport behind it: `pod-00` (the top row,
/// well above the centred dialog's own box) keeps its glyph and
/// foreground but its background darkens — the TUI cell-grid degrade of
/// the shared modal scrim every `Dialog`-backed overlay paints.
#[test]
fn modal_occlusion_open_dialog_dims_the_row_behind_it() {
    let mut driver = TuiDriver::new(ModalOcclusionDemo::new(), 100, 30);
    let (rx, ry) = driver
        .find("pod-00")
        .unwrap_or_else(|| panic!("'pod-00' row should be painted:\n{}", driver.screen()));
    let before = driver
        .style_at(rx as u16, ry as u16)
        .expect("pod-00 row cell should be on screen");

    let (ox, oy) = driver
        .find("Open dialog")
        .unwrap_or_else(|| panic!("'Open dialog' row should be painted:\n{}", driver.screen()));
    driver.click(ox, oy);
    assert!(driver.screen_contains("Confirm delete"));

    let (rx2, ry2) = driver
        .find("pod-00")
        .unwrap_or_else(|| panic!("'pod-00' row should still be painted:\n{}", driver.screen()));
    let after = driver
        .style_at(rx2 as u16, ry2 as u16)
        .expect("pod-00 row cell should be on screen");

    assert_eq!(
        before.fg, after.fg,
        "the scrim must keep the row's foreground, only dimming its background"
    );
    assert_ne!(
        before.bg,
        after.bg,
        "the row behind the open dialog should be dimmed by the scrim:\n{}",
        driver.screen()
    );
}

// ─── ChatDemo: Chat submit round-trip ─────────────────────────────
//
// `ChatDemo` owns a `Chat`; typing goes through the chat's shared
// text-edit core (character insertion). `ChatDemo` opts into
// `submit_on_enter`, so plain `Enter` submits — `Ctrl+S` remains a
// working alternative in both modes. A dropped transcript push or a dropped
// `Reaction::Redraw` on `ChatEvent::Submit` would leave the typed
// text stuck in the input box and never reach the transcript — exactly
// what this test would catch.

#[test]
fn chat_typing_and_ctrl_s_submits_message_into_transcript() {
    let mut driver = TuiDriver::new(ChatDemo::new(), 100, 30);

    for c in "hello world".chars() {
        driver.type_char(c);
    }
    assert!(
        driver.screen_contains("hello world"),
        "typed text should render in the input box before submit:\n{}",
        driver.screen()
    );

    let reaction = driver.ctrl_char('s');
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "Ctrl+S submit should redraw the transcript"
    );

    let screen = driver.screen();
    assert!(
        screen.contains("You"),
        "a submitted user turn should paint the 'You' role header:\n{screen}"
    );
    assert!(
        screen.contains("hello world"),
        "the submitted message text should appear in the transcript:\n{screen}"
    );
}

// ─── ChatDemo: submit_on_enter, hint line, Send/Stop segment ────────────────
//
// `ChatDemo::new` opts into `set_submit_on_enter(true)` and a persistent
// hint line via `set_hint`, and `Chat`'s paint always paints the
// Send/Stop segment when the row is wide enough. These drive the real
// `Chat`'s `Interactive::handle`/paint path through those affordances.

#[test]
fn chat_plain_enter_submits_when_submit_on_enter_is_set() {
    let mut driver = TuiDriver::new(ChatDemo::new(), 100, 30);

    for c in "ship it".chars() {
        driver.type_char(c);
    }
    let reaction = driver.press_named(NamedKey::Enter);
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "plain Enter should submit when submit_on_enter is set"
    );

    let screen = driver.screen();
    assert!(
        screen.contains("You") && screen.contains("ship it"),
        "the submitted message should reach the transcript:\n{screen}"
    );
}

#[test]
fn chat_shift_enter_inserts_newline_instead_of_submitting() {
    let mut driver = TuiDriver::new(ChatDemo::new(), 100, 30);

    for c in "line one".chars() {
        driver.type_char(c);
    }
    let reaction = driver.dispatch(UiEvent::KeyPressed {
        key: Key::Named(NamedKey::Enter),
        modifiers: Modifiers {
            shift: true,
            ..Default::default()
        },
        repeat: false,
    });
    assert_eq!(reaction, Reaction::Redraw);
    for c in "line two".chars() {
        driver.type_char(c);
    }

    let screen = driver.screen();
    assert!(
        screen.contains("line one") && screen.contains("line two"),
        "Shift+Enter should insert a newline, keeping both lines in the \
         input box rather than submitting:\n{screen}"
    );
    assert!(
        !screen.contains("You"),
        "no submit should have happened yet — the transcript should still \
         be empty:\n{screen}"
    );
}

#[test]
fn chat_hint_line_stays_visible_while_typing() {
    let mut driver = TuiDriver::new(ChatDemo::new(), 100, 30);
    assert!(
        driver.screen_contains("Enter to send"),
        "the persistent hint should be visible before typing:\n{}",
        driver.screen()
    );

    for c in "hello".chars() {
        driver.type_char(c);
    }
    assert!(
        driver.screen_contains("Enter to send"),
        "unlike the placeholder, the hint should still be visible after \
         typing starts:\n{}",
        driver.screen()
    );
}

#[test]
fn chat_clicking_send_segment_submits_message() {
    let mut driver = TuiDriver::new(ChatDemo::new(), 100, 30);

    for c in "clicked send".chars() {
        driver.type_char(c);
    }
    let (x, y) = driver
        .find("Send")
        .expect("Send segment should be visible next to the input box");
    let reaction = driver.click(x, y);
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "clicking Send should submit the message"
    );

    let screen = driver.screen();
    assert!(
        screen.contains("You") && screen.contains("clicked send"),
        "the message submitted via the Send click should reach the \
         transcript:\n{screen}"
    );
}

#[test]
fn chat_clicking_stop_segment_while_busy_cancels_the_reply() {
    let mut driver = TuiDriver::new(ChatDemo::new(), 100, 30);

    for c in "hi".chars() {
        driver.type_char(c);
    }
    driver.press_named(NamedKey::Enter);
    assert!(
        driver.screen_contains("Stop"),
        "the segment should read Stop while the simulated reply is \
         pending:\n{}",
        driver.screen()
    );

    let (x, y) = driver
        .find("Stop")
        .expect("Stop segment should be visible while busy");
    let reaction = driver.click(x, y);
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "clicking Stop should interrupt the simulated reply"
    );
    // Ticking further should not deliver the now-cancelled reply.
    driver.tick();
    assert!(
        !driver.screen_contains("Echo:"),
        "the simulated reply should not arrive after Stop was clicked:\n{}",
        driver.screen()
    );
}

// ─── ChatDemo: input soft-wrap + auto-grow ──────────────────────────────────
//
// `Chat`'s input layout pre-wraps to `TextInput::content_cols`,
// so a long message's words all paint across multiple visual rows inside the
// (now auto-grown) box, rather than scrolling horizontally off-screen.

#[test]
fn chat_long_message_soft_wraps_inside_the_input_box_instead_of_scrolling() {
    // A narrow viewport keeps the wrap budget small relative to the
    // message length without needing a huge string.
    let mut driver = TuiDriver::new(ChatDemo::new(), 30, 20);

    for c in "alpha bravo charlie delta echo foxtrot golf hotel".chars() {
        driver.type_char(c);
    }

    let first_word = driver
        .find_bounds("alpha")
        .expect("first word of the typed message should be visible on screen");
    let last_word = driver
        .find_bounds("hotel")
        .unwrap_or_else(|| panic!("last word should still be visible (wrapped, not scrolled off) instead of horizontally scrolled out of view:\n{}", driver.screen()));

    assert!(
        last_word.y > first_word.y,
        "a message wider than the input box should soft-wrap onto a later \
         visual row, not stay on the first word's row:\nfirst={first_word:?} last={last_word:?}\n{}",
        driver.screen()
    );
}

#[test]
fn chat_input_box_grows_taller_as_wrapped_row_count_increases() {
    // The viewport width determines the wrap budget: a narrower viewport
    // shrinks wrap boundaries and may land the last wrapped row exactly on
    // the horizontal-scroll boundary (cursor at row's end), which shifts every
    // row left one column to keep the cursor's slack visible — incidental to
    // what this test measures. This width keeps wrap boundaries clear of that
    // edge case while still exercising several rows of auto-grow.
    let mut driver = TuiDriver::new(ChatDemo::new(), 40, 20);

    // Empty input: the placeholder sits on a single (min-clamped) row —
    // record its row. The box is bottom-anchored (`compute_layout` pins
    // its bottom edge to the host rect's bottom), so growing it pushes
    // its *top* — and therefore its first visual row — further up the
    // screen (smaller y), not down.
    let placeholder_row = driver
        .find_bounds("Type a message")
        .expect("placeholder should paint in the empty input box")
        .y;

    // Type a message long enough to wrap across several visual rows.
    for c in "alpha bravo charlie delta echo foxtrot golf hotel india juliet".chars() {
        driver.type_char(c);
    }

    let first_word_row = driver
        .find_bounds("alpha")
        .expect("first word should still be visible once the box has grown")
        .y;

    assert!(
        first_word_row < placeholder_row,
        "the input box should have grown taller (more visual rows painted) \
         to fit the wrapped message, pushing its bottom-anchored top edge \
         (and the first word painted just inside it) higher up the screen \
         than the single-row placeholder used to sit:\n{}",
        driver.screen()
    );
}

// ─── ChatDemo: the "thinking" spinner schedules its own frames ─
//
// `ChatDemo` must call `Backend::request_frame_in` to animate the
// thinking spinner — without it, the spinner freezes on macOS/Windows (no
// idle poll) and stutters at 250ms on TUI/GTK (coarse fallback ceiling).

#[test]
fn chat_thinking_countdown_rearms_a_frame_per_tick_and_stops_when_the_reply_lands() {
    let mut driver = TuiDriver::new(ChatDemo::new(), 100, 30);

    // Idle: nothing animating, so nothing scheduled.
    assert_eq!(
        driver.backend().frame_requests(),
        0,
        "an idle ChatDemo must not schedule frames"
    );
    assert_eq!(driver.backend().pending_frame_delay(), None);
    assert_eq!(
        driver.tick(),
        Reaction::Continue,
        "ticking an idle ChatDemo has nothing to redraw"
    );
    assert_eq!(driver.backend().frame_requests(), 0);

    for c in "ping".chars() {
        driver.type_char(c);
    }
    driver.ctrl_char('s');

    // Submitting starts the 5-tick "thinking" delay and arms the first wake
    // from `handle` — not from `tick`, which hasn't run yet.
    assert_eq!(
        driver.backend().frame_requests(),
        1,
        "submitting should arm exactly one frame before any tick runs"
    );
    let armed = driver
        .backend()
        .pending_frame_delay()
        .expect("submit should leave a frame scheduled");
    assert!(
        armed <= std::time::Duration::from_millis(100),
        "the armed wake should be the demo's ~100ms spinner cadence, got {armed:?}"
    );

    // Four more ticks still counting down: each repaints *and* re-arms, so the
    // spinner keeps rotating without any fixed backend cadence to ride on.
    for n in 1..=4 {
        assert_eq!(
            driver.tick(),
            Reaction::Redraw,
            "tick {n} of the countdown should repaint the rotating spinner"
        );
        assert_eq!(
            driver.backend().frame_requests(),
            1 + n,
            "tick {n} should chain the next wake rather than assume one"
        );
    }

    // The fifth tick delivers the reply and stops asking: the animation is
    // over, so a further wake would be a busy-loop.
    assert_eq!(driver.tick(), Reaction::Redraw);
    assert!(
        driver.screen_contains("Echo: ping"),
        "the simulated assistant reply should land on the final countdown tick:\n{}",
        driver.screen()
    );
    assert_eq!(
        driver.backend().frame_requests(),
        5,
        "the tick that finishes the reply must not chain another wake"
    );

    // Back to idle — still no new requests, and the app goes quiet.
    assert_eq!(driver.tick(), Reaction::Continue);
    assert_eq!(
        driver.backend().frame_requests(),
        5,
        "an idle ChatDemo must not keep scheduling frames after the reply"
    );
}

// ─── ChatDemo: per-turn hit regions + collapsible turns ─────────────────────
//
// `ChatDemo::handle` wires `ChatEvent::TurnClicked { row_in_turn: 0,
// .. }` to `Chat::toggle_turn_collapsed` (the demo's own choice —
// the controller never toggles this itself). These drive the real
// click → handle → render path, exercising both the mouse (click the role
// header) and keyboard (`Tab` to focus, `Enter` to toggle) affordances the
// module doc describes, plus the mouse/keyboard focus-sync fix.

#[test]
fn chat_click_turn_header_collapses_then_reexpands_via_click() {
    let mut driver = TuiDriver::new(ChatDemo::new(), 100, 30);
    // Two deliberate, separate single clicks on the same spot — without
    // this they'd fold into a `DoubleClick`, which
    // `Chat`'s `Interactive::handle` doesn't special-case for the transcript.
    driver.set_double_click_folding(false);

    for c in "hello world".chars() {
        driver.type_char(c);
    }
    driver.ctrl_char('s');
    assert!(
        driver.screen_contains("hello world"),
        "the submitted turn's body should be visible before collapsing:\n{}",
        driver.screen()
    );

    let (x, y) = driver
        .find("You")
        .expect("the submitted turn's role header should be visible");
    let reaction = driver.click(x, y);
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "clicking a turn's role header should toggle it and redraw"
    );
    assert!(
        driver.screen_contains("You \u{25b8}"),
        "the collapsed turn should paint a fold indicator next to its role \
         header:\n{}",
        driver.screen()
    );

    // Clicking the same header again (now bearing the fold indicator) must
    // re-expand it.
    let (x, y) = driver
        .find("You \u{25b8}")
        .expect("the collapsed header should still be clickable");
    let reaction = driver.click(x, y);
    assert_eq!(reaction, Reaction::Redraw);
    assert!(
        !driver.screen_contains("You \u{25b8}"),
        "a second click on the header should re-expand the turn, removing \
         the fold indicator:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("hello world"),
        "the turn's body should be visible again once re-expanded:\n{}",
        driver.screen()
    );
}

#[test]
fn chat_click_then_enter_toggles_the_same_turn_the_mouse_focused() {
    // A click must move `Chat::focused_turn` onto the clicked turn
    // so a following `Enter` (no mouse involved) acts on it.
    let mut driver = TuiDriver::new(ChatDemo::new(), 100, 30);

    for c in "hi".chars() {
        driver.type_char(c);
    }
    driver.ctrl_char('s');
    let (x, y) = driver
        .find("You")
        .expect("the submitted turn's role header should be visible");
    driver.click(x, y);
    assert!(
        driver.screen_contains("You \u{25b8}"),
        "the click should have collapsed the turn:\n{}",
        driver.screen()
    );

    // `submit_on_enter` is set for this demo, so plain `Enter` would
    // normally submit the (empty) input — but the click above left a turn
    // focused, so `Enter` toggles that turn instead.
    let reaction = driver.press_named(NamedKey::Enter);
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "Enter while a turn is focused should toggle it, not submit"
    );
    assert!(
        !driver.screen_contains("You \u{25b8}"),
        "Enter should have re-expanded the same turn the click collapsed:\n{}",
        driver.screen()
    );
}

#[test]
fn chat_tab_then_enter_toggles_focused_turn_without_a_mouse() {
    let mut driver = TuiDriver::new(ChatDemo::new(), 100, 30);

    for c in "keyboard only".chars() {
        driver.type_char(c);
    }
    driver.ctrl_char('s');
    assert!(driver.screen_contains("keyboard only"));

    // `Tab` from the input moves focus onto turn 0 (the just-submitted
    // turn) — see `Chat`'s Tab cycle order.
    // The chat reports this as `ChatEvent::FocusedTurnChanged`, which
    // `ChatDemo::handle` applies and answers with `Reaction::Redraw`.
    let reaction = driver.press_named(NamedKey::Tab);
    assert_eq!(reaction, Reaction::Redraw);

    let reaction = driver.press_named(NamedKey::Enter);
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "Enter while Tab has focused a turn should toggle it"
    );
    assert!(
        driver.screen_contains("You \u{25b8}"),
        "Tab + Enter should collapse the focused turn with no mouse \
         involved:\n{}",
        driver.screen()
    );
}

// ─── SidebarPanelApp: sidebar item click updates main panel ─────────────────
//
// Clicking a task row is handled by `SidebarPanelApp::handle`'s `MouseDown`
// arm via `SidebarPanelHit::Content` — a different hit-test branch than the
// toolbar buttons above it. A handler that routed content clicks to the
// toolbar dispatch (or vice versa) would silently no-op here.

#[test]
fn sidebar_panel_click_task_row_selects_it_and_updates_status() {
    let mut driver = TuiDriver::new(SidebarPanelApp::new(), 100, 24);
    let before = driver.screen();

    let (x, y) = driver
        .find("Write toolbar tests")
        .unwrap_or_else(|| panic!("task row not painted:\n{before}"));
    driver.click(x, y);

    let after = driver.screen();
    assert!(
        after.contains("Selected: Write toolbar tests"),
        "clicking a sidebar task row should select it and update the status bar:\n{after}"
    );
}

// ─── FormGroupsApp: ToggleGroup click flips a rendered field ────────────────
//
// The issue's suggested scenario for this demo is "type into a field", but
// `FormGroupsApp::handle` has no keyboard text-entry arm at all for its
// `TextInput` fields (only `q`/Esc/Tab/Shift+Tab are bound — see the module
// doc comment listing "Controls"); typing into "Find"/"Replace" is simply
// not wired in this example. The demo's actual interactive surface for its
// form fields is mouse clicks on `ToggleGroup` items and `ButtonRow`
// buttons, routed through `FormGroupsApp::click` → `FormHit::Field`. This
// test exercises that real path instead: clicking the "Aa" (case-sensitive)
// toggle must flip `case_sensitive` and the status bar must reflect the new
// rendered value — a mis-routed `FormHit` or a stale `build_form()` snapshot
// would leave the status bar unchanged.

#[test]
fn form_groups_click_toggle_flips_rendered_value() {
    let mut driver = TuiDriver::new(FormGroupsApp::new(), 100, 20);
    let before = driver.screen();

    let (x, y) = driver
        .find("Aa")
        .unwrap_or_else(|| panic!("case toggle not painted:\n{before}"));
    driver.click(x, y);

    let after = driver.screen();
    assert!(
        after.contains("last: case=false"),
        "clicking the case-sensitive toggle (starts true) should flip it and show \
         case=false in the status bar:\n{after}"
    );
}

// ─── FormScrollApp: keyboard editing of Form text fields ──────────────────
//
// `Form`'s own `Interactive` decodes `KeyPressed`/`CharTyped` for the
// focused field itself. `FormScrollApp::handle` (unlike `FormGroupsApp`
// above) has no key-decoding arm of its own for its `name` field — every
// assertion below exercises `ScrolledForm::handle_event` alone turning raw keystrokes
// into `FormEvent::TextInputChanged`/`TextInputCommitted`/`FocusChanged`,
// proving "no app-side key plumbing is needed to edit a field".

#[test]
fn form_scroll_typing_into_the_already_focused_name_field_edits_it() {
    let mut driver = TuiDriver::new(FormScrollApp::new(), 100, 24);

    // `FormScrollApp::new()` starts with the name field already focused
    // (so it's reachable without a GUI-only focus ring) — typing
    // immediately edits it. No `Tab` press here; that's covered by
    // `form_scroll_tab_moves_focus_from_name_to_first_toggle_and_back`
    // below.
    driver.type_char('J');
    driver.type_char('o');
    driver.type_char('e');

    let after = driver.screen();
    // "Joe" must appear twice: once in the rendered Name field itself,
    // once in the status bar's "name = \"Joe\"" echo of the emitted
    // event. Asserting just `contains("Joe")` would also pass if the
    // form field painted nothing at all, since the status bar line
    // alone already contains it — counting occurrences ties the
    // assertion to the form field actually rendering the typed value.
    assert_eq!(
        after.matches("Joe").count(),
        2,
        "expected \"Joe\" once in the rendered Name field and once in the \
         status bar's TextInputChanged echo:\n{after}"
    );
    assert!(
        after.contains("name = \"Joe\""),
        "each keystroke should emit FormEvent::TextInputChanged, logged to \
         the status bar:\n{after}"
    );
}

#[test]
fn form_scroll_backspace_deletes_the_last_typed_char() {
    let mut driver = TuiDriver::new(FormScrollApp::new(), 100, 24);
    driver.type_char('J');
    driver.type_char('o');
    driver.type_char('e');
    driver.press_named(quadraui::NamedKey::Backspace);

    let after = driver.screen();
    assert!(
        after.contains("name = \"Jo\""),
        "Backspace should delete the trailing 'e':\n{after}"
    );
}

#[test]
fn form_scroll_enter_commits_the_name_field() {
    let mut driver = TuiDriver::new(FormScrollApp::new(), 100, 24);
    driver.type_char('J');
    driver.type_char('o');
    driver.press_named(quadraui::NamedKey::Enter);

    let after = driver.screen();
    assert!(
        after.contains("name committed: \"Jo\""),
        "Enter on a focused text field should emit TextInputCommitted, not \
         insert a newline:\n{after}"
    );
}

#[test]
fn form_scroll_tab_moves_focus_from_name_to_first_toggle_and_back() {
    let mut driver = TuiDriver::new(FormScrollApp::new(), 100, 24);

    driver.press_named(quadraui::NamedKey::Tab);
    let after_tab = driver.screen();
    assert!(
        after_tab.contains("focus → toggle-0"),
        "Tab from the name field should move focus to the first toggle:\n{after_tab}"
    );

    driver.press_named(quadraui::NamedKey::BackTab);
    let after_backtab = driver.screen();
    assert!(
        after_backtab.contains("focus → name"),
        "Shift+Tab (BackTab) should move focus back to the name field:\n{after_backtab}"
    );

    // Typing now edits the name field again, confirming focus actually
    // round-tripped rather than merely logging the right id.
    driver.type_char('X');
    let after_type = driver.screen();
    assert!(
        after_type.contains("name = \"X\""),
        "after Tab then Shift+Tab, typing should still reach the name field:\n{after_type}"
    );
}

#[test]
fn form_scroll_typing_q_while_editing_name_does_not_quit() {
    let mut driver = TuiDriver::new(FormScrollApp::new(), 100, 24);
    driver.type_char('q');
    assert!(
        !driver.exited(),
        "'q' while the name field is focused should type a 'q', not quit"
    );
    let after = driver.screen();
    assert!(
        after.contains("name = \"q\""),
        "the typed 'q' should land in the name field:\n{after}"
    );
}

// ─── FormVisibilityApp: declarative visible_when / enabled_when ───────────
//
// `FormVisibilityApp` declares its `FormVisibility` rules exactly once, in
// `new()`; every assertion below exercises `build_form`'s `apply_visibility`
// re-evaluating those same rules against the latest `ship`/`agree` values
// on each event — there is no app-side rebuild of the field list per
// keystroke (see `quadraui::visibility`'s module doc).

#[test]
fn form_visibility_toggling_ship_shows_and_hides_the_address_field() {
    let mut driver = TuiDriver::new(FormVisibilityApp::new(), 100, 24);
    // Two deliberate single clicks on the same cell, not a double-click.
    driver.set_double_click_folding(false);
    let before = driver.screen();
    assert!(
        !before.contains("Shipping address"),
        "the address field's visible_when (ship == true) should keep it out \
         of Form::fields while 'ship' starts off:\n{before}"
    );

    let (x, y) = driver
        .find("Ship to a different address")
        .unwrap_or_else(|| panic!("ship toggle not painted:\n{before}"));
    driver.click(x, y);

    let after_on = driver.screen();
    assert!(
        after_on.contains("Shipping address"),
        "turning 'ship' on should reveal the address field via \
         apply_visibility, with no app-side field-list rebuild:\n{after_on}"
    );

    driver.click(x, y);
    let after_off = driver.screen();
    assert!(
        !after_off.contains("Shipping address"),
        "turning 'ship' back off should hide the address field again:\n{after_off}"
    );
}

#[test]
fn form_visibility_agree_toggle_enables_submit_render_and_click_action() {
    let mut driver = TuiDriver::new(FormVisibilityApp::new(), 100, 24);
    // The agree-toggle click and the later Submit click land one row
    // apart; without disabling folding a second close click could be
    // read as a DoubleClick, which `handle_inner` ignores.
    driver.set_double_click_folding(false);

    let (sx, sy) = driver
        .find("Submit")
        .unwrap_or_else(|| panic!("submit button not painted:\n{}", driver.screen()));
    let disabled_fg = driver
        .style_at(sx as u16, sy as u16)
        .expect("Submit cell should be inside the screen")
        .fg;

    // The form's click routing emits FormEvent::ButtonClicked
    // regardless of `disabled` (the same posture a disabled toolbar
    // button takes) — this pins that the *app* declines to honor it
    // while enabled_when (agree == true) is false.
    driver.click(sx, sy);
    let after_disabled_click = driver.screen();
    assert!(
        after_disabled_click.contains("submits=0")
            && after_disabled_click.contains("submit ignored (disabled)"),
        "clicking Submit while 'agree' is off must not count as a submit:\n{after_disabled_click}"
    );

    let (ax, ay) = driver
        .find("I agree to the terms")
        .unwrap_or_else(|| panic!("agree toggle not painted:\n{}", driver.screen()));
    driver.click(ax, ay);

    let (sx2, sy2) = driver.find("Submit").unwrap_or_else(|| {
        panic!(
            "submit button not painted after agree flip:\n{}",
            driver.screen()
        )
    });
    let enabled_fg = driver
        .style_at(sx2 as u16, sy2 as u16)
        .expect("Submit cell should be inside the screen")
        .fg;
    assert_ne!(
        enabled_fg,
        disabled_fg,
        "enabled_when flipping true should repaint Submit out of its muted \
         disabled colour:\n{}",
        driver.screen()
    );

    driver.click(sx2, sy2);
    let after_enabled_click = driver.screen();
    assert!(
        after_enabled_click.contains("submits=1") && after_enabled_click.contains("submitted"),
        "clicking Submit while 'agree' is on should count as a submit:\n{after_enabled_click}"
    );
}

#[test]
fn form_visibility_typing_q_while_editing_address_does_not_quit() {
    let mut driver = TuiDriver::new(FormVisibilityApp::new(), 100, 24);

    // Reveal the address field, then Tab from "ship" onto it.
    let (x, y) = driver
        .find("Ship to a different address")
        .unwrap_or_else(|| panic!("ship toggle not painted:\n{}", driver.screen()));
    driver.click(x, y);
    driver.press_named(quadraui::NamedKey::Tab);

    let focused = driver.screen();
    assert!(
        focused.contains("focus → address"),
        "Tab from 'ship' should land on the now-visible address field:\n{focused}"
    );

    driver.type_char('q');
    assert!(
        !driver.exited(),
        "'q' while the address field is focused should type a 'q', not quit"
    );
    let after = driver.screen();
    assert!(
        after.contains("address = \"q\""),
        "the typed 'q' should land in the address field:\n{after}"
    );
}

// ─── FormAllFieldsApp: every FieldKind variant paints ─────────────────────
//
// Baseline: TUI's `tui::form` rasteriser paints all `FieldKind` variants,
// establishing a fixed baseline other backends are checked against.

#[test]
fn form_all_fields_paints_every_field_kind_value() {
    let driver = TuiDriver::new(FormAllFieldsApp::new(), 100, 30);
    let screen = driver.screen();
    for needle in [
        "Editor",
        "line numbers",
        "quadraui",
        "Save settings",
        "v0zerodotonezero",
        "14.00",
        "#7ab4ff",
        "Solarizedlight",
        "releasenotesgohere",
        "Filescope",
        "Casesens",
        "Runaction",
        "Buildaction",
        "2024-03-15",
        "Banana",
    ] {
        assert!(
            screen.contains(needle),
            "expected {needle:?} painted somewhere on screen:\n{screen}"
        );
    }
}

// ─── FormControlWidthApp: Fill / Fixed / Content control-width modes ────
//
// All three rows share one label column ("Fill"/"Fixed"/"Content"), so
// their controls all start at the same column regardless of mode — only
// each mode's resolved *width* differs. D1's acceptance criterion: "one
// aligned control column, no clipped input."

#[test]
fn form_control_width_all_modes_share_the_same_control_column() {
    let driver = TuiDriver::new(FormControlWidthApp::new(), 60, 10);

    let fill = driver
        .find_bounds("stretches")
        .expect("Fill row's value is painted");
    let fixed = driver
        .find_bounds("exact width")
        .expect("Fixed row's value is painted");
    let content = driver
        .find_bounds("sized to value")
        .expect("Content row's value is painted");

    assert_eq!(
        fill.x,
        fixed.x,
        "Fill and Fixed controls should start at the same column:\n{}",
        driver.screen()
    );
    assert_eq!(
        fill.x,
        content.x,
        "Fill and Content controls should start at the same column:\n{}",
        driver.screen()
    );
}

#[test]
fn form_control_width_fill_stretches_to_the_row_right_edge() {
    let driver = TuiDriver::new(FormControlWidthApp::new(), 60, 10);
    let fill = driver
        .find_bounds("stretches")
        .expect("Fill row's value is painted");
    let row = driver
        .screen()
        .lines()
        .nth(fill.y as usize)
        .unwrap_or_default()
        .to_string();
    // `Fill` stretches to the row's right edge, so its closing `]`
    // lands at the last column of the row, whatever that row's width
    // happens to be.
    let last_col = row.chars().count().saturating_sub(1);
    assert_eq!(
        row.chars().nth(last_col),
        Some(']'),
        "Fill's box should reach the row's right edge:\n{}",
        driver.screen()
    );
}

#[test]
fn form_control_width_fixed_ignores_content_length() {
    let driver = TuiDriver::new(FormControlWidthApp::new(), 60, 10);
    let fixed = driver
        .find_bounds("exact width")
        .expect("Fixed row's value is painted");
    let row = driver
        .screen()
        .lines()
        .nth(fixed.y as usize)
        .unwrap_or_default()
        .to_string();
    // `Fixed(20.0)`'s box spans `[control_start, control_start + 20)`.
    // `fixed.x` is the value text's column, one past `control_start`
    // (the `[` cell) — so the closing `]` is 18 columns further right,
    // whatever column the control column itself starts at.
    const FIXED_WIDTH: usize = 20;
    let closing_col = fixed.x as usize + FIXED_WIDTH - 2;
    assert_eq!(
        row.chars().nth(closing_col),
        Some(']'),
        "Fixed's box should close at its exact configured width:\n{}",
        driver.screen()
    );
}

#[test]
fn form_control_width_content_sizes_to_its_own_value() {
    let driver = TuiDriver::new(FormControlWidthApp::new(), 60, 10);
    let content = driver
        .find_bounds("sized to value")
        .expect("Content row's value is painted");
    let row = driver
        .screen()
        .lines()
        .nth(content.y as usize)
        .unwrap_or_default()
        .to_string();
    // `Content`'s box is sized to its own value's natural width (the
    // value's char count + 2 for brackets). `content.x` is the value
    // text's column, one past `control_start` — the closing `]` lands
    // `value_len` columns further right, whatever column the control
    // column itself starts at.
    let value_len = "sized to value".chars().count();
    let closing_col = content.x as usize + value_len;
    assert_eq!(
        row.chars().nth(closing_col),
        Some(']'),
        "Content's box should close right after its own value:\n{}",
        driver.screen()
    );
}

// ─── FormComboBoxApp: FieldKind::ComboBox hosted in a ScrolledForm ───────────
//
// The form forwards every key straight into the embedded
// `ComboBox` and translates its `ComboBoxEvent` into one of the four
// `FormEvent::ComboBox*` events (see `primitives::form::contract`'s
// "ComboBox fields" doc section). The app only *applies* those events —
// these tests exercise that routing, and the app's own dropdown-overlay
// paint, end to end through the real example and the TUI renderer.
//
// The demo starts with an empty, uncommitted combo box (no seeded text),
// so the status bar's `fruit=` echo stays blank until a value is
// committed — `screen_contains` assertions below never collide with it.

#[test]
fn form_combo_box_starts_closed_with_nothing_committed() {
    let driver = TuiDriver::new(FormComboBoxApp::new(), 60, 14);
    let screen = driver.screen();
    assert!(
        screen.contains("fruit= |"),
        "nothing is committed until Enter is pressed:\n{screen}"
    );
    assert!(
        !screen.contains("Apple"),
        "the dropdown must stay closed (and painting no options) until a \
         key opens it:\n{screen}"
    );
}

#[test]
fn form_combo_box_typing_narrows_the_filtered_dropdown() {
    let mut driver = TuiDriver::new(FormComboBoxApp::new(), 60, 14);
    driver.type_char('c');
    let after_c = driver.screen();
    for needle in ["Apricot", "Cherry", "Cranberry"] {
        assert!(
            after_c.contains(needle),
            "typing 'c' should open the dropdown filtered to every option \
             whose name contains a 'c':\n{after_c}"
        );
    }

    driver.type_char('h');
    let after_ch = driver.screen();
    assert!(
        after_ch.contains("Cherry"),
        "typing 'ch' should keep 'Cherry' in the narrowed list:\n{after_ch}"
    );
    for needle in ["Apricot", "Cranberry"] {
        assert!(
            !after_ch.contains(needle),
            "typing 'ch' should filter {needle:?} out of the dropdown, \
             since it doesn't contain that substring:\n{after_ch}"
        );
    }
}

#[test]
fn form_combo_box_arrow_keys_move_the_highlight_between_filtered_rows() {
    let mut driver = TuiDriver::new(FormComboBoxApp::new(), 60, 14);
    driver.type_char('a');
    driver.type_char('n');
    let screen = driver.screen();
    assert!(
        screen.contains("Banana") && screen.contains("Cranberry"),
        "typing 'an' should filter the dropdown down to exactly 'Banana' \
         and 'Cranberry':\n{screen}"
    );

    let banana_pos = driver.find_bounds("Banana").expect("Banana row painted");
    let baseline_banana = driver
        .style_at(banana_pos.x as u16, banana_pos.y as u16)
        .expect("Banana row has a style");

    driver.press_named(quadraui::NamedKey::Down);
    let banana_pos = driver.find_bounds("Banana").expect("Banana row painted");
    let cranberry_pos = driver
        .find_bounds("Cranberry")
        .expect("Cranberry row painted");
    let highlighted_banana = driver
        .style_at(banana_pos.x as u16, banana_pos.y as u16)
        .expect("Banana row has a style");
    let unhighlighted_cranberry = driver
        .style_at(cranberry_pos.x as u16, cranberry_pos.y as u16)
        .expect("Cranberry row has a style");
    assert_ne!(
        highlighted_banana, baseline_banana,
        "the first Down press should highlight 'Banana', the first \
         filtered row, changing its row style"
    );

    driver.press_named(quadraui::NamedKey::Down);
    let banana_pos = driver.find_bounds("Banana").expect("Banana row painted");
    let cranberry_pos = driver
        .find_bounds("Cranberry")
        .expect("Cranberry row painted");
    let banana_after_second_down = driver
        .style_at(banana_pos.x as u16, banana_pos.y as u16)
        .expect("Banana row has a style");
    let cranberry_after_second_down = driver
        .style_at(cranberry_pos.x as u16, cranberry_pos.y as u16)
        .expect("Cranberry row has a style");
    assert_eq!(
        banana_after_second_down, baseline_banana,
        "the second Down press should move the highlight off 'Banana', \
         restoring its unhighlighted row style"
    );
    assert_ne!(
        cranberry_after_second_down, unhighlighted_cranberry,
        "the second Down press should move the highlight onto \
         'Cranberry', changing its row style"
    );
}

#[test]
fn form_combo_box_enter_commits_the_highlighted_option_and_closes_the_dropdown() {
    let mut driver = TuiDriver::new(FormComboBoxApp::new(), 60, 14);
    driver.type_char('a');
    driver.type_char('n');
    driver.press_named(quadraui::NamedKey::Down);
    driver.press_named(quadraui::NamedKey::Down);
    driver.press_named(quadraui::NamedKey::Enter);

    let after = driver.screen();
    assert!(
        after.contains("fruit=Cranberry"),
        "Enter should commit the highlighted option ('Cranberry', the \
         second Down's target) and the app should persist + echo it:\n{after}"
    );
    assert!(
        !after.contains("Apple"),
        "committing should close the dropdown, so no option rows paint \
         any more:\n{after}"
    );
}

#[test]
fn form_combo_box_escape_cancels_back_to_the_committed_value() {
    let mut driver = TuiDriver::new(FormComboBoxApp::new(), 60, 14);
    driver.type_char('a');
    driver.type_char('n');
    let mid = driver.screen();
    assert!(
        mid.contains("Banana") && mid.contains("Cranberry"),
        "setup: typing 'an' should open the dropdown filtered to 'Banana' \
         and 'Cranberry':\n{mid}"
    );

    driver.press_named(quadraui::NamedKey::Escape);
    let after = driver.screen();
    assert!(
        after.contains("fruit= |"),
        "Escape should cancel the in-flight edit, reverting the field to \
         its (still-empty) committed value:\n{after}"
    );
    assert!(
        !after.contains("Banana") && !after.contains("Cranberry"),
        "Escape should close the dropdown, so filtered rows stop \
         painting:\n{after}"
    );
}

#[test]
fn form_combo_box_q_quits_only_when_the_dropdown_is_closed() {
    let mut driver = TuiDriver::new(FormComboBoxApp::new(), 60, 14);
    driver.type_char('c');
    assert!(
        !driver.exited(),
        "typing 'c' opens the dropdown and must not quit"
    );

    driver.type_char('q');
    assert!(
        !driver.exited(),
        "'q' while the dropdown is open should type into the combo box's \
         filter text, not quit — the field consumes it just like any \
         other character"
    );

    driver.press_named(quadraui::NamedKey::Escape);
    assert!(
        !driver.exited(),
        "Escape while the dropdown is open should cancel the edit, not \
         quit"
    );

    driver.type_char('q');
    assert!(
        driver.exited(),
        "'q' should quit once the dropdown is closed and nothing is being \
         edited"
    );
}

// ─── FormDropdownApp: FieldKind::Dropdown hosted in a ScrolledForm ──────────
//
// A `Dropdown`'s option list is the form's own floating popup, queued by
// `ScrolledForm` and painted above the frame — the app never draws it.
// Focus alone leaves it closed; Enter (or a field press) latches it open,
// and `Up`/`Down` live-commit `selected_idx` via
// `FormEvent::DropdownChanged` on every keystroke, open or not (see
// `primitives::form::contract`'s "Dropdown fields" doc section).

#[test]
fn form_dropdown_is_closed_on_focus_and_enter_opens_every_option() {
    let mut driver = TuiDriver::new(FormDropdownApp::new(), 60, 14);
    let screen = driver.screen();
    assert!(
        screen.contains("One Dark"),
        "the focused field paints its selected option:\n{screen}"
    );
    for needle in ["Solarized Light", "Gruvbox"] {
        assert!(
            !screen.contains(needle),
            "focus alone must leave the option list closed:\n{screen}"
        );
    }
    assert!(
        screen.contains("theme=One Dark"),
        "the status bar should echo the initially-selected option:\n{screen}"
    );

    driver.press_named(quadraui::NamedKey::Enter);
    let screen = driver.screen();
    for needle in ["Solarized Light", "Gruvbox"] {
        assert!(
            screen.contains(needle),
            "Enter on the focused dropdown should open its popup listing \
             every option:\n{screen}"
        );
    }
    assert!(
        screen.contains("theme=One Dark"),
        "opening the list must not change the selection:\n{screen}"
    );
    assert!(!driver.exited());
}

#[test]
fn form_dropdown_click_on_the_field_opens_the_option_list() {
    let mut driver = TuiDriver::new(FormDropdownApp::new(), 60, 14);
    let field = driver
        .find_bounds("One Dark")
        .expect("the dropdown field paints its selected option");
    driver.click(field.x, field.y);
    let screen = driver.screen();
    for needle in ["Solarized Light", "Gruvbox"] {
        assert!(
            screen.contains(needle),
            "a press on the dropdown field should open its popup:\n{screen}"
        );
    }
    assert!(
        screen.contains("theme=One Dark"),
        "the press that opens the list must not change the selection:\n{screen}"
    );
}

#[test]
fn form_dropdown_down_arrow_live_commits_the_next_option() {
    let mut driver = TuiDriver::new(FormDropdownApp::new(), 60, 14);
    driver.press_named(quadraui::NamedKey::Enter);
    let solarized_pos = driver
        .find_bounds("Solarized Light")
        .expect("Solarized Light row painted in the open popup");
    let baseline_solarized = driver
        .style_at(solarized_pos.x as u16, solarized_pos.y as u16)
        .expect("Solarized Light row has a style");

    driver.press_named(quadraui::NamedKey::Down);
    let screen = driver.screen();
    assert!(
        screen.contains("theme=Solarized Light"),
        "Down should immediately commit the next option — no separate \
         confirm step — and the status bar should reflect it:\n{screen}"
    );

    let solarized_pos = driver
        .find_bounds("Solarized Light")
        .expect("Solarized Light row still painted");
    let highlighted_solarized = driver
        .style_at(solarized_pos.x as u16, solarized_pos.y as u16)
        .expect("Solarized Light row has a style");
    assert_ne!(
        highlighted_solarized, baseline_solarized,
        "the newly-selected row's style should change to the popup's \
         selected-row highlight"
    );
}

#[test]
fn form_dropdown_up_arrow_at_the_first_option_does_not_wrap() {
    let mut driver = TuiDriver::new(FormDropdownApp::new(), 60, 14);
    driver.press_named(quadraui::NamedKey::Up);
    let screen = driver.screen();
    assert!(
        screen.contains("theme=One Dark"),
        "Up at the first option must not wrap around to the last one:\n{screen}"
    );
}

#[test]
fn form_dropdown_q_quits() {
    let mut driver = TuiDriver::new(FormDropdownApp::new(), 60, 14);
    assert!(!driver.exited());
    driver.type_char('q');
    assert!(
        driver.exited(),
        "'q' should quit — a Dropdown field has no text to type into, \
         unlike ComboBox's filter box"
    );
}

// ─── FormDatePickerApp: FieldKind::DatePicker hosted in a ScrolledForm ───────
//
// The form forwards arrow/page keys straight into the
// embedded `DatePicker`'s own `navigate` method (see
// `primitives::form::contract`'s "Date picker fields" doc section) rather than
// decoding them itself — these tests exercise that routing end to end
// through the real example app and TUI renderer.

#[test]
fn form_date_picker_shows_the_initial_focused_date() {
    let driver = TuiDriver::new(FormDatePickerApp::new(), 100, 12);
    let screen = driver.screen();
    assert!(
        screen.contains("2024-03-15"),
        "the field should paint the picker's initial focused date before \
         any key is pressed:\n{screen}"
    );
    assert!(
        screen.contains("confirmed=none"),
        "nothing is confirmed until Enter is pressed:\n{screen}"
    );
}

#[test]
fn form_date_picker_right_arrow_scrubs_the_focused_day_without_confirming() {
    let mut driver = TuiDriver::new(FormDatePickerApp::new(), 100, 12);
    driver.press_named(quadraui::NamedKey::Right);

    let after = driver.screen();
    assert!(
        after.contains("2024-03-16"),
        "Right should move the picker's in-flight focused day forward by \
         one, rendered via the FormState date-edit overlay even though \
         the app has not persisted anything yet:\n{after}"
    );
    assert!(
        after.contains("confirmed=none"),
        "moving the focused day must not itself emit FormEvent::DateChanged \
         — only Enter confirms:\n{after}"
    );
}

#[test]
fn form_date_picker_page_down_moves_the_focused_day_by_a_month() {
    let mut driver = TuiDriver::new(FormDatePickerApp::new(), 100, 12);
    driver.press_named(quadraui::NamedKey::PageDown);

    let after = driver.screen();
    assert!(
        after.contains("2024-04-15"),
        "PageDown should move the focused day forward by one month:\n{after}"
    );
}

#[test]
fn form_date_picker_enter_confirms_the_focused_day() {
    let mut driver = TuiDriver::new(FormDatePickerApp::new(), 100, 12);
    driver.press_named(quadraui::NamedKey::Right);
    driver.press_named(quadraui::NamedKey::Right);
    driver.press_named(quadraui::NamedKey::Enter);

    let after = driver.screen();
    assert!(
        after.contains("2024-03-17"),
        "two Right presses then Enter should confirm the third day forward, \
         not the original focused date:\n{after}"
    );
    assert!(
        after.contains("confirmed=2024-03-17"),
        "Enter should emit FormEvent::DateChanged, which the app persists \
         and echoes in the status bar:\n{after}"
    );
}

#[test]
fn form_date_picker_right_arrow_after_enter_scrubs_past_the_confirmed_day() {
    let mut driver = TuiDriver::new(FormDatePickerApp::new(), 100, 12);
    driver.press_named(quadraui::NamedKey::Right);
    driver.press_named(quadraui::NamedKey::Enter);
    driver.press_named(quadraui::NamedKey::Right);

    let after = driver.screen();
    assert!(
        after.contains("2024-03-17"),
        "a Right press after Enter must keep scrubbing from the confirmed \
         day, not redraw the stale confirmed date — the field paints the \
         live focused position while it stays focused, never `selected`:\n{after}"
    );
    assert!(
        after.contains("confirmed=2024-03-16"),
        "the earlier confirmation must still be the app's persisted value \
         until the next Enter:\n{after}"
    );
}

#[test]
fn form_date_picker_q_quits() {
    let mut driver = TuiDriver::new(FormDatePickerApp::new(), 100, 12);
    driver.type_char('q');
    assert!(
        driver.exited(),
        "'q' should quit — unlike FormScrollApp's text field, this demo has \
         no field that consumes plain character keys"
    );
}

// ─── ChartApp: state-derived axis labels + gridlines ──────────────────────
//
// `ChartApp::new()` starts on the sparkline view, whose `Chart` has no
// `x_label`/`y_label`/`show_grid` — so the axis-label/gridline codepath in
// `tui::chart::paint_axis_labels` never runs on the first frame. Pressing
// '2' switches to the line-chart view, whose `Chart` sets
// `x_label: Some("Time (s)")`, `y_label: Some("Usage")`, `y_ticks:
// Some(5)`, and `show_grid: true` — this is the real "switch to a chart
// with known data, assert axis labels and gridlines render" scenario named
// in the issue. A dropped `paint_axis_labels` call or a `show_grid` check
// that never fires would leave the axis text and the '┄' gridline glyph
// off the screen even though the chart itself repaints.

#[test]
fn chart_switching_to_line_view_paints_axis_labels_and_gridlines() {
    let mut driver = TuiDriver::new(ChartApp::new(), 100, 30);
    let before = driver.screen();
    assert!(
        !before.contains("Time (s)") && !before.contains("Usage"),
        "sparkline view has no axis labels configured, so none should paint:\n{before}"
    );

    driver.type_char('2');

    let after = driver.screen();
    assert!(
        after.contains("Time (s)"),
        "line chart's x_label should paint below the plot area:\n{after}"
    );
    // `paint_axis_labels` only paints the y_label up to `col < px` (the
    // plot area's left edge, reserved for tick-value labels) — for this
    // chart's y-axis gutter that clips "Usage" to its first 4 chars. That
    // clip is real, deterministic layout behavior (see
    // `tui/chart.rs::paint_axis_labels`), not a rendering bug this test
    // should paper over.
    assert!(
        after.contains("Usag"),
        "line chart's y_label should paint left of the plot area:\n{after}"
    );
    // State-derived gridline positions: y_range (0.0, 100.0) with
    // y_ticks: Some(5) produces tick values at 20/40/60/80 (the interior
    // ticks; 0 and 100 land on the plot area's edges and are excluded by
    // the `row > pa.y && row < pa.y + pa.height` interior check).
    for tick in ["80", "60", "40", "20"] {
        assert!(
            after.contains(tick),
            "y-axis tick label {tick:?} should paint at its data-derived row:\n{after}"
        );
    }
    assert!(
        after.contains('┄'),
        "line chart sets show_grid: true with y_ticks: Some(5), so horizontal \
         gridline glyphs should paint across the plot area at each tick row:\n{after}"
    );
}

// ─── ChartApp: stacked vs grouped multi-series bars ───────────────────────
//
// `ChartApp` shares one three-series dataset across two bar views — '3'
// and '4' paint the same numbers composed two different ways. The TUI bar
// painter must handle all series, not drop the rest. `Failed` is
// `[10, 0, 35, 20, 5]`: its zero at index 1 contributes no rows and does
// not shift segments below or above it.

/// Height (in `█` rows) of every screen column, left to right.
fn bar_column_heights(screen: &str) -> Vec<usize> {
    let rows: Vec<&str> = screen.lines().collect();
    let width = rows.iter().map(|r| r.chars().count()).max().unwrap_or(0);
    (0..width)
        .map(|col| {
            rows.iter()
                .filter(|row| row.chars().nth(col) == Some('█'))
                .count()
        })
        .collect()
}

/// Column heights collapsed to one entry per run of equal-height
/// columns — i.e. one entry per painted bar (stacked slots are painted
/// full-slot-width; grouped sub-bars are narrower).
fn bar_runs(screen: &str) -> Vec<usize> {
    let mut runs: Vec<usize> = Vec::new();
    for h in bar_column_heights(screen) {
        if runs.last() != Some(&h) {
            runs.push(h);
        }
    }
    // Drop the leading/trailing empty gutter columns.
    while runs.first() == Some(&0) {
        runs.remove(0);
    }
    while runs.last() == Some(&0) {
        runs.pop();
    }
    runs
}

#[test]
fn chart_stacked_bar_view_paints_every_series_scaled_to_column_totals() {
    let mut driver = TuiDriver::new(ChartApp::new(), 100, 30);
    driver.type_char('3');
    let screen = driver.screen();

    assert!(
        screen.contains("Bar (stacked)"),
        "status bar should name the stacked view:\n{screen}"
    );
    for label in ["OK", "Slow", "Failed"] {
        assert!(
            screen.contains(label),
            "legend should name every bar series, missing {label:?}:\n{screen}"
        );
    }

    // One run per x-position: a stack is painted across the whole slot,
    // so all of a slot's columns share a height.
    let runs = bar_runs(&screen);
    assert_eq!(
        runs.len(),
        5,
        "expected one full-width stack per x-position, got {runs:?}:\n{screen}"
    );

    // Heights track the column totals (170, 290, 240, 400, 115), not just
    // the tallest single value or one series alone.
    let tallest = *runs.iter().max().unwrap() as f64;
    assert!(tallest > 0.0, "no bars painted:\n{screen}");
    let expected = [170.0, 290.0, 240.0, 400.0, 115.0];
    for (i, &total) in expected.iter().enumerate() {
        let want = total / 400.0 * tallest;
        let got = runs[i] as f64;
        assert!(
            (got - want).abs() <= 1.0,
            "stack {i} is {got} rows, expected ~{want:.1} for a column total of {total} \
             (all runs: {runs:?}):\n{screen}"
        );
    }
    // Index 1 is the zeroed `Failed` value: its stack is exactly
    // OK+Slow, so a zero series neither adds rows nor shifts the rest.
    assert!(runs[1] > runs[2], "290 should out-top 240: {runs:?}");
}

#[test]
fn chart_grouped_bar_view_paints_series_side_by_side() {
    let mut driver = TuiDriver::new(ChartApp::new(), 100, 30);
    driver.type_char('3');
    let stacked = driver.screen();
    driver.type_char('4');
    let grouped = driver.screen();

    assert!(
        grouped.contains("Bar (grouped)"),
        "status bar should name the grouped view:\n{grouped}"
    );
    for label in ["OK", "Slow", "Failed"] {
        assert!(
            grouped.contains(label),
            "legend should name every bar series, missing {label:?}:\n{grouped}"
        );
    }

    // Each x-position is now three narrower bars of independent height,
    // so the grid carries many more distinct-height runs than the five
    // full-width stacks.
    let grouped_runs = bar_runs(&grouped);
    assert!(
        grouped_runs.len() >= 10,
        "expected side-by-side sub-bars, got {grouped_runs:?}:\n{grouped}"
    );

    // A zero-valued sub-bar paints nothing while its neighbours stay put.
    assert!(
        grouped_runs.contains(&0),
        "the zeroed `Failed` sub-bar should be empty, not shifted: {grouped_runs:?}\n{grouped}"
    );

    // Grouped bars are thirds of a slot scaled to the tallest single
    // value, so they cover far less of the plot than the stacks do.
    let stacked_cells: usize = bar_column_heights(&stacked).iter().sum();
    let grouped_cells: usize = bar_column_heights(&grouped).iter().sum();
    assert!(
        grouped_cells > 0 && grouped_cells < stacked_cells,
        "grouped ({grouped_cells}) should fill less than stacked ({stacked_cells})"
    );
}

// ─── IndicatorsApp: toggling cancellable paints/clears '×' ─────────────────
//
// `IndicatorsApp::handle`'s `'c'` arm flips `self.cancellable`, which
// the progress bar's cell painter uses to decide whether to reserve a
// 3-cell cancel affordance and paint the '×' glyph into it. This is the
// "toggle indicator state, assert symbol change" scenario named in the
// issue — a dropped `cancellable` flag (or a cancel-bounds calc that never
// paints the glyph) would leave the bar looking identical before and after
// the toggle.

#[test]
fn indicators_toggling_cancellable_paints_and_clears_cancel_symbol() {
    let mut driver = TuiDriver::new(IndicatorsApp::new(), 100, 20);
    let before = driver.screen();
    assert!(
        !before.contains('×'),
        "cancellable starts false, so no cancel glyph should paint yet:\n{before}"
    );

    driver.type_char('c');
    let toggled_on = driver.screen();
    assert!(
        toggled_on.contains('×'),
        "toggling 'c' should enable the cancel affordance and paint '×':\n{toggled_on}"
    );
    assert!(
        toggled_on.contains("Cancel enabled"),
        "status bar should report the new state:\n{toggled_on}"
    );

    driver.type_char('c');
    let toggled_off = driver.screen();
    assert!(
        !toggled_off.contains('×'),
        "toggling 'c' again should disable the cancel affordance and clear '×':\n{toggled_off}"
    );
}

// ─── ControlsApp: button/radio/switch focus, activation and clicks ────────
//
// `tui_controls` is the first example to exercise the `draw_button`
// `Backend` trait method alongside `RadioGroup`'s and `Switch`'s own
// widget-contract paint (`DrawsPrimitives::draw_primitive`). It stacks
// one button per `ButtonVariant` (Primary, Secondary, Danger,
// Warning, Icon) above the radio group and the switch, so Tab walks all
// five buttons before it reaches the group. These tests drive the real
// `ControlsApp` through Tab-focus, Space/Enter activation, arrow-key
// radio selection, the `i`/`n` icon toggles and a mouse click, asserting
// on the painted text each primitive's TUI rasteriser produces
// (`[ Label ]` for the button, `(•) Label` for the selected radio
// option).

/// Tabs needed to walk off the last button and onto the radio group —
/// one per button row. Derived from the labels the example paints, so it
/// tracks `BUTTON_COUNT` rather than restating it.
const CONTROLS_BUTTON_LABELS: [&str; 5] = ["OK", "Cancel", "Delete", "Overwrite", "*"];

#[test]
fn controls_button_click_increments_and_repaints_label() {
    let mut driver = TuiDriver::new(ControlsApp::new(), 60, 12);
    let before = driver.screen();
    assert!(
        before.contains("[ v OK ]"),
        "the Primary button should start unclicked, with its fallback icon:\n{before}"
    );

    driver.press_named(NamedKey::Enter);
    let after = driver.screen();
    assert!(
        after.contains("[ v OK (1x) ]"),
        "Enter should activate the focused button and repaint its label:\n{after}"
    );
    assert!(
        after.contains("Button 0 clicked"),
        "status bar should report the click:\n{after}"
    );
}

#[test]
fn controls_mouse_click_on_button_activates_it() {
    let mut driver = TuiDriver::new(ControlsApp::new(), 60, 12);
    let (x, y) = driver.find("OK").expect("button label should be on screen");

    driver.click(x, y);
    let after = driver.screen();
    assert!(
        after.contains("[ v OK (1x) ]"),
        "clicking the button should activate it:\n{after}"
    );
}

/// A click on the `Danger` row activates *that* button, not the focused
/// `Primary` one — the per-row hit test has to pick the right index.
#[test]
fn controls_mouse_click_on_the_danger_button_activates_only_that_row() {
    let mut driver = TuiDriver::new(ControlsApp::new(), 60, 12);
    let (x, y) = driver
        .find("Delete")
        .expect("the Danger button label should be on screen");

    driver.click(x, y);
    let after = driver.screen();
    assert!(
        after.contains("[ ! Delete (1x) ]"),
        "clicking the Danger row should activate it:\n{after}"
    );
    assert!(
        after.contains("[ v OK ]"),
        "the Primary row must stay unclicked:\n{after}"
    );
    assert!(
        after.contains("Button 2 clicked"),
        "status bar should report which row was clicked:\n{after}"
    );
}

#[test]
fn controls_tab_cycles_focus_to_radio_group_and_arrow_keys_move_selection() {
    let mut driver = TuiDriver::new(ControlsApp::new(), 60, 12);
    let before = driver.screen();
    assert!(
        before.contains("(\u{2022}) Light"),
        "Light should start selected:\n{before}"
    );

    // Tab walks every button row first, then lands on the radio group.
    for _ in 0..CONTROLS_BUTTON_LABELS.len() {
        driver.press_named(NamedKey::Tab);
    }
    driver.press_named(NamedKey::Down);
    let after = driver.screen();
    assert!(
        after.contains("(\u{2022}) Dark"),
        "Down should move the radio selection to Dark once the group has focus:\n{after}"
    );
    assert!(
        after.contains("Radio -> 1"),
        "status bar should report the new selection:\n{after}"
    );
}

#[test]
fn controls_mouse_click_on_radio_option_selects_it() {
    let mut driver = TuiDriver::new(ControlsApp::new(), 60, 12);
    let (x, y) = driver
        .find("Auto")
        .expect("Auto option label should be on screen");

    driver.click(x, y);
    let after = driver.screen();
    assert!(
        after.contains("(\u{2022}) Auto"),
        "clicking the Auto row should select it:\n{after}"
    );
    assert!(
        after.contains("Radio -> 2"),
        "status bar should report the new selection:\n{after}"
    );
}

/// `draw_button_with_state` tints the button's background when
/// `InteractionState` reports it hovered — pins the *visual* consequence,
/// not just that `ControlsApp` compiles against the new trait method.
/// Mirrors `toolbar_hover_paints_hover_background_at_the_cursor`.
#[test]
fn controls_button_hover_paints_hover_background_at_the_cursor() {
    let mut driver = TuiDriver::new(ControlsApp::new(), 60, 12);

    let before = driver.screen();
    let (x, y) = driver
        .find("OK")
        .unwrap_or_else(|| panic!("button label should be on screen:\n{before}"));
    let resting_bg = driver
        .style_at(x as u16, y as u16)
        .expect("button cell should be inside the screen")
        .bg;

    driver.mouse_move(x, y);

    let hovered_bg = driver
        .style_at(x as u16, y as u16)
        .expect("button cell should be inside the screen")
        .bg;
    assert_ne!(
        hovered_bg,
        resting_bg,
        "hovering the button should paint its hover background:\n{}",
        driver.screen()
    );

    // Moving off the button clears the hover.
    driver.mouse_move(0.0, 0.0);
    let after_bg = driver
        .style_at(x as u16, y as u16)
        .expect("button cell should be inside the screen")
        .bg;
    assert_eq!(
        after_bg,
        resting_bg,
        "moving off the button should clear the hover background:\n{}",
        driver.screen()
    );
}

#[test]
fn controls_tab_to_switch_and_space_toggles_it() {
    let mut driver = TuiDriver::new(ControlsApp::new(), 60, 12);

    // Every button row, then the radio group, then the switch.
    for _ in 0..CONTROLS_BUTTON_LABELS.len() + 1 {
        driver.press_named(NamedKey::Tab);
    }
    driver.press(Key::Char(' '));
    let after = driver.screen();
    assert!(
        after.contains("Switch -> true"),
        "Space on the focused switch should toggle it and repaint the status bar:\n{after}"
    );
}

/// The switch is the last row of the stack; on a 12-row terminal it has
/// to land *above* the bottom status bar, not under it. Pins the knob's
/// row relative to the status bar text rather than at a fixed `y`.
#[test]
fn controls_switch_row_stays_above_the_status_bar() {
    let mut driver = TuiDriver::new(ControlsApp::new(), 60, 12);

    let knob = driver
        .find_bounds("\u{25cf}")
        .expect("the switch knob should be painted on screen");
    let status = driver
        .find_bounds("q=quit")
        .expect("the status bar should be painted on screen");
    assert!(
        knob.y < status.y,
        "the switch must not be painted underneath the status bar:\n{}",
        driver.screen()
    );

    // Toggling it moves the knob along the track, still on its own row.
    for _ in 0..CONTROLS_BUTTON_LABELS.len() + 1 {
        driver.press_named(NamedKey::Tab);
    }
    driver.press(Key::Char(' '));
    let toggled = driver
        .find_bounds("\u{25cf}")
        .expect("the knob should still be painted once the switch is on");
    assert_eq!(
        toggled.y,
        knob.y,
        "the knob should stay on the switch row:\n{}",
        driver.screen()
    );
    assert!(
        toggled.x > knob.x,
        "toggling the switch on should slide the knob to the far end of the track:\n{}",
        driver.screen()
    );
}

/// Every `ButtonVariant` gets a row: the four labelled variants paint
/// bracket chrome, `Icon` paints its bare glyph with none.
#[test]
fn controls_paints_one_row_per_button_variant() {
    let driver = TuiDriver::new(ControlsApp::new(), 60, 12);
    let screen = driver.screen();

    for label in [
        "[ v OK ]",
        "[ x Cancel ]",
        "[ ! Delete ]",
        "[ ! Overwrite ]",
    ] {
        assert!(
            screen.contains(label),
            "expected the {label:?} row:\n{screen}"
        );
    }
    assert!(
        !screen.contains("[ * ]"),
        "the Icon variant paints no bracket chrome:\n{screen}"
    );
    let icon_row = driver
        .find_bounds("*")
        .expect("the Icon variant's bare glyph should be painted");
    let warning_row = driver
        .find_bounds("Overwrite")
        .expect("the Warning row should be painted");
    assert_eq!(
        icon_row.y,
        warning_row.y + 1.0,
        "the Icon row follows the Warning row:\n{screen}"
    );
}

/// `Danger`/`Warning` carry their intent in the foreground colour on
/// TUI — both the label and its bracket chrome — so each must differ
/// from the `Primary` row's foreground and from each other.
#[test]
fn controls_danger_and_warning_rows_paint_a_distinct_foreground() {
    let driver = TuiDriver::new(ControlsApp::new(), 60, 12);

    let fg_of = |needle: &str| {
        let at = driver
            .find_bounds(needle)
            .unwrap_or_else(|| panic!("{needle:?} should be painted:\n{}", driver.screen()));
        driver
            .style_at(at.x as u16, at.y as u16)
            .expect("label cell should be inside the screen")
            .fg
    };

    let primary = fg_of("Cancel");
    let danger = fg_of("Delete");
    let warning = fg_of("Overwrite");

    assert_ne!(
        danger,
        primary,
        "a Danger label must not paint in the ordinary foreground:\n{}",
        driver.screen()
    );
    assert_ne!(
        warning,
        primary,
        "a Warning label must not paint in the ordinary foreground:\n{}",
        driver.screen()
    );
    assert_ne!(
        danger,
        warning,
        "Danger and Warning must be distinguishable from each other:\n{}",
        driver.screen()
    );
}

/// `i` drops every button's icon; the labels stay, one cell narrower by
/// the icon and its gap.
#[test]
fn controls_i_toggles_the_button_icons_off_and_back_on() {
    let mut driver = TuiDriver::new(ControlsApp::new(), 60, 12);
    assert!(
        driver.screen_contains("icons=on"),
        "icons should start on:\n{}",
        driver.screen()
    );

    driver.type_char('i');
    let off = driver.screen();
    assert!(
        off.contains("[ Delete ]"),
        "'i' should drop the leading icon from the label:\n{off}"
    );
    assert!(
        !off.contains("[ ! Delete ]"),
        "the icon must be gone, not just moved:\n{off}"
    );
    assert!(
        off.contains("icons=off"),
        "the status bar should report the icons are off:\n{off}"
    );

    driver.type_char('i');
    let on = driver.screen();
    assert!(
        on.contains("[ ! Delete ]"),
        "'i' again should bring the icon back:\n{on}"
    );
}

/// `n` switches the painted icon from `Icon::fallback` to `Icon::glyph`
/// — the Nerd Font half of the same descriptor.
#[test]
fn controls_n_switches_the_icon_to_its_nerd_font_glyph() {
    let mut driver = TuiDriver::new(ControlsApp::new(), 60, 12);
    let before = driver.screen();
    assert!(
        before.contains("[ ! Delete ]") && !before.contains('\u{f071}'),
        "the plain-text fallback paints while Nerd Fonts are off:\n{before}"
    );

    driver.type_char('n');
    let after = driver.screen();
    assert!(
        after.contains("[ \u{f071} Delete ]"),
        "'n' should swap in the Nerd Font glyph:\n{after}"
    );
    assert!(
        after.contains("nerd-fonts=on"),
        "the status bar should report Nerd Fonts are on:\n{after}"
    );
}

// ─── MarkdownDemo: heading, nested list, table, link, wrap, scroll ────────
//
// `MarkdownDemo::render` paints a `Markdown` widget over the full
// viewport. This test pins that contract at the whole-example level: a
// regression in the widget or a dropped widget registration in
// `MarkdownDemo::frame_tree` would surface here even though the
// primitive-level widget-contract tests still pass.

#[test]
fn markdown_demo_renders_heading_list_table_and_link() {
    let driver = TuiDriver::new(MarkdownDemo::new(), 100, 30);
    let screen = driver.screen();

    assert!(
        screen.contains("Markdown widget demo"),
        "the heading's text should render:\n{screen}"
    );
    assert!(
        screen.contains('\u{2022}') && screen.contains('\u{25E6}') && screen.contains('\u{25AA}'),
        "all three nested-list marker glyphs should render:\n{screen}"
    );
    assert!(
        screen.contains("alpha") && screen.contains("beta"),
        "the table's body cells should render:\n{screen}"
    );
    assert!(
        screen.contains('\u{2502}') && screen.contains('\u{251c}'),
        "the table should paint box-drawing borders, not raw |---| syntax:\n{screen}"
    );
    assert!(
        !screen.lines().any(|l| l.contains("---")),
        "the raw markdown table separator must never paint:\n{screen}"
    );
    assert!(
        screen.contains("the quadraui repo"),
        "the link's text should render:\n{screen}"
    );
}

#[test]
fn markdown_demo_click_on_the_link_reports_its_url() {
    let mut driver = TuiDriver::new(MarkdownDemo::new(), 100, 30);
    let (x, y) = driver
        .find("the quadraui repo")
        .expect("the link's text is painted somewhere on screen");
    driver.click(x, y);
    assert!(
        driver
            .app()
            .clicked_links
            .iter()
            .any(|url| url == "https://example.com/quadraui"),
        "a click on the link should report its URL: {:?}",
        driver.app().clicked_links
    );
}

#[test]
fn markdown_demo_wheel_scrolls_to_the_documents_last_line() {
    let mut driver = TuiDriver::new(MarkdownDemo::new(), 40, 8);
    assert!(
        !driver.screen_contains("END-OF-DOCUMENT"),
        "the last line should not be visible before scrolling:\n{}",
        driver.screen()
    );
    for _ in 0..200 {
        driver.dispatch(UiEvent::Scroll {
            widget: None,
            position: Point::new(2.0, 2.0),
            delta: quadraui::ScrollDelta { x: 0.0, y: -1.0 },
        });
    }
    assert!(
        driver.screen_contains("END-OF-DOCUMENT"),
        "scrolling all the way down should reach the document's last line:\n{}",
        driver.screen()
    );
}

// ─── ToastApp: triggering + dismissing a toast ─────────────────────────────
//
// The issue's suggested scenario is "trigger a toast, assert it appears;
// advance time, assert it disappears" — but `ToastApp` (and the
// `ToastOverlay` primitive it drives) has no time-based auto-dismiss wired
// in; `primitives::toast`'s own doc comment says lifecycle/auto-dismiss is
// an app concern this demo simply doesn't implement. Its real dismiss path
// is a click on the toast's '×' affordance, routed through
// `ToastHit::Dismiss` in `ToastApp::handle`'s `MouseDown` arm. This test
// exercises that real appear/disappear round-trip instead: `ToastApp::new`
// seeds exactly one toast ("Welcome"), so its '×' is the only dismiss
// glyph on screen — unambiguous to `find`. Clicking it makes the toast
// disappear; pressing '2' afterward triggers a fresh Success toast that
// appears. A mis-routed `ToastHit` or a stale `self.toasts` retain would
// leave the dismissed toast on screen; a dropped `Reaction::Redraw` or a
// broken `add_toast` would leave the new one off it.

#[test]
fn toast_dismiss_click_removes_it_then_trigger_adds_a_new_one() {
    let mut driver = TuiDriver::new(ToastApp::new(), 100, 24);
    let before = driver.screen();
    assert!(
        before.contains("Welcome"),
        "ToastApp::new seeds a Welcome toast:\n{before}"
    );

    let (x, y) = driver
        .find("×")
        .unwrap_or_else(|| panic!("no dismiss glyph painted for the seeded toast:\n{before}"));
    driver.click(x, y);

    let after_dismiss = driver.screen();
    assert!(
        !after_dismiss.contains("Welcome"),
        "clicking the dismiss glyph should remove the toast from the stack:\n{after_dismiss}"
    );

    driver.type_char('2');
    let after_add = driver.screen();
    assert!(
        after_add.contains("Success notification"),
        "pressing '2' should trigger and paint a new Success toast:\n{after_add}"
    );
}

// ─── ToastActionsApp: multi-action toast, keyboard focus ──────────────────
//
// `ToastActionsApp::new` seeds one toast with two actions ("Install",
// "Don't ask again") plus the dismiss `×`. Action labels paint on their own
// row, `Tab` gives stack keyboard focus, Tab/Left/Right cycle buttons, `Enter`
// activates the focused one, and a plain mouse click on the dismiss glyph also
// works — proving keyboard and mouse routing coexist.

#[test]
fn toast_actions_app_renders_both_actions_on_their_own_row() {
    let driver = TuiDriver::new(ToastActionsApp::new(), 100, 24);
    let screen = driver.screen();
    assert!(
        screen.contains("Install Markdown Language Server?"),
        "seeded toast's title should paint:\n{screen}"
    );
    assert!(
        screen.contains("Install") && screen.contains("Don't ask again"),
        "both action labels should paint:\n{screen}"
    );
}

#[test]
fn toast_actions_app_keyboard_focus_cycles_and_enter_activates_install() {
    let mut driver = TuiDriver::new(ToastActionsApp::new(), 100, 24);

    // Unfocused: Tab gives the stack focus (not consumed as app-level
    // navigation) — the status bar's hint flips to the focused-mode text.
    driver.press_named(NamedKey::Tab);
    let focused = driver.screen();
    assert!(
        focused.contains("Esc=dismiss"),
        "Tab while unfocused should focus the toast stack:\n{focused}"
    );

    // Dismiss -> Install -> Don't ask again: two Tabs from dismiss lands
    // on "Install" (the first action).
    driver.press_named(NamedKey::Tab);
    driver.press_named(NamedKey::Enter);

    let after = driver.screen();
    assert!(
        !after.contains("Install Markdown Language Server?"),
        "Enter on the focused Install action should dismiss the toast:\n{after}"
    );
}

#[test]
fn toast_actions_app_mouse_dismiss_still_works_alongside_the_controller() {
    let mut driver = TuiDriver::new(ToastActionsApp::new(), 100, 24);
    let before = driver.screen();
    let (x, y) = driver
        .find("×")
        .unwrap_or_else(|| panic!("no dismiss glyph painted for the seeded toast:\n{before}"));
    driver.click(x, y);
    let after = driver.screen();
    assert!(
        !after.contains("Install Markdown Language Server?"),
        "clicking the dismiss glyph should still work with no keyboard focus involved:\n{after}"
    );
}

// ─── TooltipDemo: border vocabulary + title round-trip ────────────────────
//
// `TooltipDemo` starts at `TooltipBorder::Full` with a title, so the
// initial screen should show a closed box (all four corner glyphs) with
// the title text embedded in the top row. Pressing '1' switches to
// `Sides`: the corners and top/bottom rule disappear but the left/right
// `│` bars (and the title, which `Sides` never renders) stay gone.
// Pressing '3' switches to `None`: no border chrome at all, not even the
// side bars. Pressing 't' toggles the title independently of the border
// choice. A regression in `Tooltip::border`/`Tooltip::title` plumbing, or
// in the TUI rasteriser's per-variant chrome selection, shows up here as
// the wrong glyphs (or the title) persisting after a mode switch.

#[test]
fn tooltip_demo_initial_screen_is_a_full_box_with_title() {
    let driver = TuiDriver::new(TooltipDemo::new(), 60, 12);
    let screen = driver.screen();
    assert!(
        screen.contains("Tooltip content"),
        "tooltip text should paint:\n{screen}"
    );
    assert!(
        screen.contains('┌')
            && screen.contains('┐')
            && screen.contains('└')
            && screen.contains('┘'),
        "TooltipDemo starts at TooltipBorder::Full — all four corners should paint:\n{screen}"
    );
    assert!(
        screen.contains("Info"),
        "TooltipDemo starts with the title shown — it should be embedded in the top border row:\n{screen}"
    );
}

#[test]
fn tooltip_demo_key_1_switches_to_sides_border_and_drops_the_title() {
    let mut driver = TuiDriver::new(TooltipDemo::new(), 60, 12);
    driver.type_char('1');
    let screen = driver.screen();
    assert!(
        screen.contains("Tooltip content"),
        "tooltip text should still paint under Sides:\n{screen}"
    );
    assert!(
        !screen.contains('┌')
            && !screen.contains('┐')
            && !screen.contains('└')
            && !screen.contains('┘'),
        "Sides never draws top/bottom chrome or corners:\n{screen}"
    );
    assert!(
        screen.contains('│'),
        "Sides still draws the left/right bars:\n{screen}"
    );
    assert!(
        !screen.contains("Info"),
        "Sides has no top rule to embed a title in — it must not render:\n{screen}"
    );
}

#[test]
fn tooltip_demo_key_3_switches_to_none_border_dropping_all_chrome() {
    let mut driver = TuiDriver::new(TooltipDemo::new(), 60, 12);
    driver.type_char('3');
    let screen = driver.screen();
    assert!(
        screen.contains("Tooltip content"),
        "tooltip text should still paint under None:\n{screen}"
    );
    assert!(
        !screen.contains('┌') && !screen.contains('│'),
        "None draws no border chrome at all — not even side bars:\n{screen}"
    );
}

#[test]
fn tooltip_demo_key_t_toggles_the_title_independently_of_the_border() {
    let mut driver = TuiDriver::new(TooltipDemo::new(), 60, 12);
    assert!(
        driver.screen().contains("Info"),
        "starts with the title shown"
    );

    driver.type_char('t');
    let after_off = driver.screen();
    assert!(
        !after_off.contains("Info"),
        "'t' should hide the title:\n{after_off}"
    );
    assert!(
        after_off.contains('┌'),
        "toggling the title must not affect the border, still Full:\n{after_off}"
    );

    driver.type_char('t');
    let after_on = driver.screen();
    assert!(
        after_on.contains("Info"),
        "'t' again should bring the title back:\n{after_on}"
    );
}

// ─── AiTranscript: appended turn renders below prior turns ─────────────────
//
// `AiTranscript::send_next` (invoked on `ChatEvent::Submit`)
// pushes a user turn followed by a markdown-rendered assistant turn onto
// the `Chat`'s transcript, on top of the seeded system greeting.
// This is the "append a turn, assert it renders below prior turns"
// scenario named in the issue: the seeded greeting must still be present
// (prior turns aren't clobbered) and the new turns' text must appear after
// submitting — a dropped `Reaction::Redraw` on `Submit` or a
// `push_turn`/`push_turn_markdown` call that overwrote instead of
// appended would leave this failing.
//
// `Chat`'s Ctrl+S submit is a no-op on an empty
// `input_buf` (`ctrl_s_on_empty_input_ignored`, chat_controller.rs), even
// though `AiTranscript::send_next` ignores the *typed* text and always
// sends the next canned `EXCHANGES` entry — so a character has to be
// typed first to make the real submit gesture fire, exactly as a live
// user would.

#[test]
fn ai_transcript_submit_appends_turn_below_prior_turns() {
    let mut driver = TuiDriver::new(AiTranscript::new(), 100, 30);
    let before = driver.screen();
    assert!(
        before.contains("Connected."),
        "seeded system greeting should paint on the first frame:\n{before}"
    );

    driver.type_char('x');
    let reaction = driver.ctrl_char('s');
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "submitting the canned prompt should redraw the transcript"
    );

    let after = driver.screen();
    assert!(
        after.contains("Connected."),
        "the prior system turn should still be present, not overwritten:\n{after}"
    );
    assert!(
        after.contains("How do I convert markdown to styled text?"),
        "the newly submitted user turn should render:\n{after}"
    );
    assert!(
        after.contains("Markdown"),
        "the assistant's markdown-rendered reply heading should render below it:\n{after}"
    );
}

// ─── #306: input/selection demo backfill ────────────────────────────────────
//
// text_input, folder_picker, search_panel, multi_tree (DebugSidebar), and
// data_table — the input/typing/focus/selection-state batch. `text_input`
// and `data_table` already had driver coverage from earlier issues; the tests
// below round each demo out to its acceptance criteria's own scenario rather
// than duplicating what's already there.

/// text_input: clearing the field all the way back (not just one char)
/// restores the placeholder and resets the cursor to column 1 — a distinct
/// deletion-boundary scenario from `text_input_backspace_deletes_a_char`
/// above (which only removes one of two characters and never re-empties
/// the field).
#[test]
fn text_input_backspacing_to_empty_restores_placeholder() {
    let mut driver = TuiDriver::new(TextInputDemo::new(), 100, 30);
    // "zq" (not a substring of the placeholder text below) so the
    // post-clear assertion can't false-positive against placeholder prose.
    driver.type_char('z');
    driver.type_char('q');
    assert!(
        driver.screen_contains("zq"),
        "typed text should render before clearing:\n{}",
        driver.screen()
    );

    driver.press_named(NamedKey::Backspace);
    driver.press_named(NamedKey::Backspace);

    let screen = driver.screen();
    assert!(
        !screen.contains("zq"),
        "backspacing both characters must remove the typed text:\n{screen}"
    );
    assert!(
        screen.contains("Type something"),
        "an empty field should show the placeholder again:\n{screen}"
    );
    assert!(
        screen.contains("col 1"),
        "cursor should be back at column 1 after clearing:\n{screen}"
    );
}

/// folder_picker: `FolderPickerApp` flattens the whole
/// directory tree up front (see `FolderPicker::rooted_at`'s
/// `collect_dir_entries` walk) rather than descending one level at a
/// time, so "navigate down a directory" here means selecting a real
/// subdirectory entry (not `.` or `..`) and confirming it — the picker
/// then closes and the status bar's visible path updates to that
/// directory. `..` is always entry 0 when the root has a parent, `.` is
/// always entry 1, so two `Down` presses lands on the first real
/// subdirectory of the process's cwd (which always has at least one —
/// `src` — since this runs inside the quadraui crate).
#[test]
fn folder_picker_navigating_into_a_subdirectory_updates_visible_path() {
    let mut driver = TuiDriver::new(FolderPickerApp::new(), 100, 30);
    let before = driver.screen();
    assert!(
        before.contains("Open Folder picker"),
        "initial status should show the open-picker hint:\n{before}"
    );

    driver.press_named(NamedKey::Down); // off ".." onto "."
    driver.press_named(NamedKey::Down); // onto the first real subdirectory
    driver.press_named(NamedKey::Enter); // confirm the selected directory

    let after = driver.screen();
    assert_ne!(
        before, after,
        "confirming a directory should change the screen"
    );
    assert!(
        after.contains("Confirmed:"),
        "status bar should switch to the confirmed-path message:\n{after}"
    );
    assert!(
        !after.contains("Open Folder picker"),
        "the picker should be dismissed after confirming:\n{after}"
    );
}

/// folder_picker: the confirmed-path status must survive a root whose
/// absolute path is longer than the terminal is wide.
///
/// `StatusBar::layout` keeps the highest-priority right segment even when
/// it alone overflows the bar, and right segments paint after left ones — so
/// a right segment carrying the full confirmed path used to blank the whole
/// "Confirmed: …" message once the checkout lived under a long directory.
/// This test pins the behaviour to a root it controls instead of the
/// checkout's, so the regression stays visible.
#[test]
fn folder_picker_confirmed_status_survives_a_path_longer_than_the_screen() {
    // 140-char directory name ⇒ an absolute path comfortably wider than
    // the 100-column screen below, whatever tempdir's base is.
    let long_name = "q".repeat(140);
    let tmp = tempfile::Builder::new()
        .prefix(&long_name)
        .tempdir()
        .expect("create temp dir");
    std::fs::create_dir(tmp.path().join("childdir")).expect("create child dir");
    assert!(
        tmp.path().join("childdir").display().to_string().len() > 100,
        "the temp root must be wider than the screen for this test to mean anything"
    );

    let mut driver = TuiDriver::new(FolderPickerApp::with_root(tmp.path()), 100, 30);
    driver.press_named(NamedKey::Down); // off ".." onto "."
    driver.press_named(NamedKey::Down); // onto "childdir"
    driver.press_named(NamedKey::Enter); // confirm it

    let after = driver.screen();
    assert!(
        after.contains("Confirmed:"),
        "the confirmed-path message must stay visible even when the path \
         is longer than the bar is wide:\n{after}"
    );
    assert!(
        after.contains("✓ childdir"),
        "the right segment should show the confirmed directory's leaf name:\n{after}"
    );
    assert!(
        !after.contains("Open Folder picker"),
        "the picker should be dismissed after confirming:\n{after}"
    );
}

// ─── FilePickerApp: compose::FilePicker demo ─────────────────────
//
// Drives `FilePicker` directly — no `PlatformServices` involved
// — the same "app owns the controller, no backend branching" shape
// `FolderPickerApp` above already has. See `tui_file_picker.rs`.

/// Open mode: filtering down to a known file and confirming it updates
/// the status bar with the real path — proves paint + fuzzy-filter +
/// Enter-confirms-a-file all wire correctly through the example's own
/// `AppLogic`, not just the controller's unit tests.
#[test]
fn file_picker_app_open_mode_confirms_a_filtered_file() {
    let tmp = tempfile::tempdir().expect("create temp dir");
    std::fs::write(tmp.path().join("target.txt"), b"").expect("write file");

    let mut driver = TuiDriver::new(FilePickerApp::with_root(tmp.path()), 100, 30);
    let before = driver.screen();
    assert!(
        before.contains("Open File picker"),
        "initial status should show the open-picker hint:\n{before}"
    );

    for c in "target".chars() {
        driver.type_char(c);
    }
    driver.press_named(NamedKey::Enter);

    let after = driver.screen();
    assert!(
        after.contains("Opened:") && after.contains("target.txt"),
        "typing a filter that narrows to target.txt then Enter must confirm it:\n{after}"
    );
}

/// Save mode: reopening with `s` seeds the picker with `untitled.txt`
/// (`FilePickerApp`'s own reopen handler) — confirming immediately must
/// save under that name, the same "seeded name survives an immediate
/// Enter" contract `compose::file_picker`'s own regression test pins.
#[test]
fn file_picker_app_save_mode_confirms_seeded_filename() {
    let tmp = tempfile::tempdir().expect("create temp dir");
    let mut driver = TuiDriver::new(FilePickerApp::with_root(tmp.path()), 100, 30);

    // Dismiss the initial Open-mode picker, then reopen in Save mode.
    driver.press_named(NamedKey::Escape);
    driver.type_char('s');
    let mid = driver.screen();
    assert!(
        mid.contains("Save File picker"),
        "reopening with 's' should show the Save-mode hint:\n{mid}"
    );

    driver.press_named(NamedKey::Enter);
    let after = driver.screen();
    assert!(
        after.contains("Saved:") && after.contains("untitled.txt"),
        "immediate Enter in Save mode must confirm the seeded filename:\n{after}"
    );
}

/// Open mode: `j`/`k` move the selection the same way `Down`/`Up` do,
/// driven through the real example path (not just the controller's own
/// unit tests) so the vim shortcuts unified with `FolderPicker`
/// are pinned end to end.
#[test]
fn file_picker_app_open_mode_vim_keys_navigate_and_confirm() {
    let tmp = tempfile::tempdir().expect("create temp dir");
    std::fs::write(tmp.path().join("a.rs"), b"").expect("write file");
    std::fs::write(tmp.path().join("b.rs"), b"").expect("write file");

    let mut driver = TuiDriver::new(FilePickerApp::with_root(tmp.path()), 100, 30);
    // Entries: [.., a.rs, b.rs] — 'j' twice lands on b.rs, 'k' once back
    // onto a.rs.
    driver.type_char('j');
    driver.type_char('j');
    driver.type_char('k');
    driver.press_named(NamedKey::Enter);

    let after = driver.screen();
    assert!(
        after.contains("Opened:") && after.contains("a.rs"),
        "'j'/'k' must navigate the selection in Open mode, confirming a.rs:\n{after}"
    );
}

/// Save mode: `-`/`j`/`k` must type into the destination filename, not
/// navigate — the query *is* the filename in this mode, so routing them
/// as the vim shortcuts would make real filenames (`my-journal.md`)
/// untypeable and `-` actively destructive (it would clear the query via
/// `navigate_up`). Driven through the real example path, pinning the
/// fix end to end rather than just at the controller's own unit level.
#[test]
fn file_picker_app_save_mode_vim_chars_type_into_filename() {
    let tmp = tempfile::tempdir().expect("create temp dir");
    let mut driver = TuiDriver::new(FilePickerApp::with_root(tmp.path()), 100, 30);

    // Dismiss the initial Open-mode picker, then reopen in Save mode
    // (seeded with "untitled.txt") and clear the seeded name.
    driver.press_named(NamedKey::Escape);
    driver.type_char('s');
    for _ in 0.."untitled.txt".len() {
        driver.press_named(NamedKey::Backspace);
    }

    for c in "my-journal.md".chars() {
        driver.type_char(c);
    }
    driver.press_named(NamedKey::Enter);

    let after = driver.screen();
    assert!(
        after.contains("Saved:") && after.contains("my-journal.md"),
        "'-'/'j'/'k' must type into the Save-mode filename, not navigate:\n{after}"
    );
}

// ─── MessageDialogApp: compose::MessageDialog demo ──
//
// Drives `MessageDialog` directly — no `PlatformServices`
// involved. See `tui_message_dialog_app.rs`.

/// Enter with no navigation activates the default-focused button ("Save").
#[test]
fn message_dialog_app_enter_resolves_default_button() {
    let mut driver = TuiDriver::new(MessageDialogApp::new(), 100, 20);
    let before = driver.screen();
    assert!(
        before.contains("Save changes?"),
        "initial status should prompt for a choice:\n{before}"
    );
    driver.press_named(NamedKey::Enter);
    let after = driver.screen();
    assert!(
        after.contains("Resolved: save"),
        "Enter with no navigation must resolve the default button:\n{after}"
    );
}

/// Escape resolves to the cancel button ("Discard") even though it isn't
/// the keyboard-focused one — `MessageDialog`'s "there's always
/// something to degrade to" contract.
#[test]
fn message_dialog_app_escape_resolves_cancel_button() {
    let mut driver = TuiDriver::new(MessageDialogApp::new(), 100, 20);
    driver.press_named(NamedKey::Escape);
    let after = driver.screen();
    assert!(
        after.contains("Resolved: discard"),
        "Escape must resolve the cancel button:\n{after}"
    );
}

/// `MessageDialogButton::spec` (a `Danger` override on "Discard") carries
/// through `MessageDialog::new` into the `DialogButton` it
/// builds, and paints in `theme.error_fg` — the "Danger" intent colour —
/// through the same bracket-chrome path a standalone `Button` uses.
#[test]
fn message_dialog_app_discard_button_paints_with_the_danger_spec_tint() {
    let driver = TuiDriver::new(MessageDialogApp::new(), 100, 20);
    let bounds = driver
        .find_bounds("Discard")
        .expect("Discard button label must be visible on the initial frame");
    let theme = driver.backend().theme();
    let style = driver
        .style_at(bounds.x as u16, bounds.y as u16)
        .expect("Discard button label cell must be styled");
    assert_eq!(
        style.fg,
        quadraui::tui::ratatui_color(theme.error_fg),
        "a MessageDialogButton::spec with ButtonVariant::Danger must tint the label in \
         theme.error_fg, not the plain legacy colour"
    );
}

/// Right (move focus) then Enter resolves the *non-default* button —
/// proves the focus-cycling state machine reaches the app, not just the
/// Enter/Escape fast paths above.
#[test]
fn message_dialog_app_right_then_enter_resolves_discard() {
    let mut driver = TuiDriver::new(MessageDialogApp::new(), 100, 20);
    driver.press_named(NamedKey::Right);
    driver.press_named(NamedKey::Enter);
    let after = driver.screen();
    assert!(
        after.contains("Resolved: discard"),
        "moving focus right then confirming must resolve the second button:\n{after}"
    );
}

/// search_panel: typing into the (mock) search input updates
/// `SearchPanelApp::query` and the status bar echoes it as "Searching:
/// <query>" — the module doc comment calls this a "mock" that "cycles
/// fake results" rather than a real substring filter (`build_tree_rows`
/// renders `self.results` unconditionally, ignoring `self.query`), so the
/// closest real "filtered results" signal this demo exposes is that
/// status-bar echo plus the still-visible fake result rows underneath it.
#[test]
fn search_panel_typing_updates_the_search_status() {
    let mut driver = TuiDriver::new(SearchPanelApp::new(), 100, 30);
    assert!(
        driver.screen_contains("src/main.rs"),
        "fake result rows should render before typing:\n{}",
        driver.screen()
    );

    for c in "main".chars() {
        driver.type_char(c);
    }

    let screen = driver.screen();
    assert!(
        screen.contains("Searching: main"),
        "typed query should echo in the status bar:\n{screen}"
    );
    assert!(
        screen.contains("src/main.rs"),
        "result rows should still be visible while searching:\n{screen}"
    );
}

/// multi_tree / DebugSidebar: all four sections render fully expanded
/// side by side (no collapse/expand chevron). The nearest "drill into a node"
/// interaction is `Tab` (moves the active-section pointer) followed by `Down`
/// (selects that section's first child row) — proving keyboard focus actually
/// follows the active section rather than staying on previously-selected rows.
#[test]
fn multi_tree_tab_then_down_selects_a_row_in_the_newly_active_section() {
    let mut driver = TuiDriver::new(DebugSidebar::new(), 100, 40);
    assert!(
        driver.screen_contains("active: section 0"),
        "VARIABLES (section 0) should be active initially:\n{}",
        driver.screen()
    );

    driver.press_named(NamedKey::Tab); // active section -> 1 (WATCH)
    assert!(
        driver.screen_contains("active: section 1"),
        "Tab should move the active section to WATCH (section 1):\n{}",
        driver.screen()
    );

    driver.press_named(NamedKey::Down);
    let screen = driver.screen();
    assert!(
        screen.contains("sel→1 [0]"),
        "Down after Tab should select WATCH's own first row (w0), not \
         VARIABLES' — proving focus followed the newly active section:\n{screen}"
    );
}

// ─── SidebarRevealDemo: Sidebar::reveal ────────────────────────────────────
//
// `DebugSidebar` above uses `ScrollMode::WholePanel`, where the rendered
// viewport is driven by a single panel-level scroll offset, not each
// section's own scroll offset — under that mode, even
// *interactive* arrow-key nav never moves the screen, so it can't prove
// anything about `reveal`. `SidebarRevealDemo` (`examples/common/
// sidebar_reveal_demo.rs`) stays on `Sidebar`'s default
// `PerSection` scroll mode instead, so `reveal`'s call to
// `TreeNavCore::scroll_to_visible` has a real, on-screen effect these
// tests can read back off the rendered grid — not by inspecting
// `scroll_offset` (see the `compose::sidebar::tests` module note
// by the same name for the unit-level state-transition coverage).

/// `reveal` scrolls a programmatically-selected, currently off-screen row
/// into view. The demo's 30-row ITEMS section only shows ~8 rows at a
/// time, so `item29` (the section's last row) starts off-screen; `g`
/// reveals it with no click and no arrow key.
#[test]
fn sidebar_reveal_scrolls_offscreen_row_into_view() {
    let mut driver = TuiDriver::new(SidebarRevealDemo::new(), 60, 10);
    let before = driver.screen();
    assert!(
        !before.contains("item29"),
        "item29 should start off-screen (only ~8 of 30 rows fit):\n{before}"
    );

    driver.type_char('g'); // reveal(0, [29], ...) — programmatic, not interactive nav

    let after = driver.screen();
    assert!(
        after.contains("item29"),
        "reveal should scroll item29 into view:\n{after}"
    );
    assert!(
        after.contains("reveal→0 [29]"),
        "status bar should confirm reveal ran:\n{after}"
    );
}

/// `reveal` selects the target row, not just scrolls to it. Proven
/// behaviorally: `TreeNavCore::move_selection_by` treats "no selection yet"
/// specially — pressing Up with nothing selected jumps to the last row, not up
/// by one. If `reveal` had only scrolled, Up afterward would land back there.
/// It instead lands on the previous row, which is only possible if `reveal`
/// already selected it.
#[test]
fn sidebar_reveal_selects_the_row_so_interactive_nav_continues_from_it() {
    let mut driver = TuiDriver::new(SidebarRevealDemo::new(), 60, 10);
    driver.type_char('g'); // reveal(0, [29], ...)
    assert!(
        driver.screen_contains("reveal→0 [29]"),
        "reveal should have run:\n{}",
        driver.screen()
    );

    driver.press_named(NamedKey::Up);

    let screen = driver.screen();
    assert!(
        screen.contains("sel→0 [28]"),
        "Up after reveal should move selection down from item29 to item28 — \
         landing on item29 again would mean reveal never selected it:\n{screen}"
    );
}

/// `reveal` on a collapsed section expands it first, then scrolls. A collapsed
/// section's body renders zero rows, so a version that scrolled without
/// expanding would be a silent no-op.
#[test]
fn sidebar_reveal_expands_a_collapsed_section_then_scrolls() {
    let mut driver = TuiDriver::new(SidebarRevealDemo::new(), 60, 10);
    assert!(
        driver.screen_contains("item0"),
        "item0 should be visible before collapsing:\n{}",
        driver.screen()
    );

    driver.type_char('z'); // collapse the ITEMS section
    let collapsed = driver.screen();
    assert!(
        collapsed.contains("ITEMS"),
        "the section header should remain after collapsing:\n{collapsed}"
    );
    assert!(
        !collapsed.contains("item0"),
        "collapsing must hide the section's rows:\n{collapsed}"
    );

    driver.type_char('g'); // reveal(0, [29], ...) on the collapsed section

    let after = driver.screen();
    assert!(
        after.contains("item29"),
        "reveal must expand the collapsed section before scrolling item29 into view:\n{after}"
    );
}

// ─── SidebarPanelBodyDemo: `SidebarPanelBody` composer ─────────────────────

/// Default chrome mode is `HeaderAndSearch`: the header text and the
/// (empty-query) search placeholder are both visible, painted by one
/// settings chrome paint — exactly the "header + search" combination
/// this rung needs without hand-rolling per backend.
#[test]
fn sidebar_panel_body_starts_with_header_and_search_chrome() {
    let driver = TuiDriver::new(SidebarPanelBodyDemo::new(), 60, 12);
    let screen = driver.screen();
    assert!(
        screen.contains("ITEMS"),
        "header row should be visible:\n{screen}"
    );
    assert!(
        screen.contains("Filter items"),
        "search row should show the placeholder while empty/unfocused:\n{screen}"
    );
    assert!(
        screen.contains("chrome=header+search"),
        "status bar should confirm the starting chrome mode:\n{screen}"
    );
}

/// `c` cycles the chrome mode; the composer's `layout()` must actually
/// reserve/free the chrome rows it claims to — proven by the first body
/// row (`item0`) moving up one row once the header disappears, not just
/// by the header text itself vanishing.
#[test]
fn sidebar_panel_body_cycle_removes_chrome_and_shifts_body_up() {
    let mut driver = TuiDriver::new(SidebarPanelBodyDemo::new(), 60, 12);
    let before_row = driver
        .find("item0")
        .unwrap_or_else(|| panic!("item0 should be visible:\n{}", driver.screen()));

    driver.type_char('c'); // HeaderAndSearch → None (see ChromeMode::next)

    let after = driver.screen();
    assert!(
        !after.contains("ITEMS"),
        "header row should be gone once chrome is None:\n{after}"
    );
    assert!(
        after.contains("chrome=none"),
        "status bar should confirm the new chrome mode:\n{after}"
    );
    let after_row = driver
        .find("item0")
        .unwrap_or_else(|| panic!("item0 should still be visible:\n{after}"));
    assert!(
        after_row.1 < before_row.1,
        "removing the 2-row header+search chrome should move item0 up \
         (before y={}, after y={}):\n{after}",
        before_row.1,
        after_row.1
    );
}

/// `c` twice lands on `Header`-only chrome: the title row stays, but the
/// search row (and its placeholder) must not — proving the composer
/// treats the two variants independently rather than always painting
/// both rows the settings chrome can produce.
#[test]
fn sidebar_panel_body_header_only_mode_has_no_search_row() {
    let mut driver = TuiDriver::new(SidebarPanelBodyDemo::new(), 60, 12);
    driver.type_char('c'); // HeaderAndSearch → None
    driver.type_char('c'); // None → Header

    let screen = driver.screen();
    assert!(
        screen.contains("chrome=header"),
        "status bar should confirm Header-only mode:\n{screen}"
    );
    assert!(
        screen.contains("ITEMS"),
        "header row should still be visible:\n{screen}"
    );
    assert!(
        !screen.contains("Filter items"),
        "search row/placeholder must not appear in header-only mode:\n{screen}"
    );
}

/// `/` focuses the search row (header+search mode only) and typed
/// characters filter the body's rows — proving the body widget the
/// composer painted is reading the same query the chrome row displays,
/// not two independent copies of it.
#[test]
fn sidebar_panel_body_search_query_filters_body_rows() {
    let mut driver = TuiDriver::new(SidebarPanelBodyDemo::new(), 60, 12);
    assert!(
        driver.screen_contains("item0"),
        "item0 should be visible unfiltered:\n{}",
        driver.screen()
    );

    driver.type_char('/'); // focus the search row
    for ch in "item1".chars() {
        driver.type_char(ch);
    }

    let screen = driver.screen();
    assert!(
        screen.contains("item1"),
        "item1 matches the \"item1\" query and should render (also proves \
         the query itself shows in the search row):\n{screen}"
    );
    assert!(
        !screen.contains("item0"),
        "item0 does not contain \"item1\" and should be filtered out:\n{screen}"
    );
}

/// `↓` moves the panel's scroll offset — the composer reserved a scrollbar
/// gutter and the demo paints a real `Scrollbar` into `layout.scrollbar_rect`.
/// Scrolling far enough brings the last row into view, proving the gutter
/// geometry is what the demo actually used for the scrollbar's track.
#[test]
fn sidebar_panel_body_scroll_reaches_last_row() {
    let mut driver = TuiDriver::new(SidebarPanelBodyDemo::new(), 60, 12);
    let before = driver.screen();
    assert!(
        !before.contains("item39"),
        "item39 (last of 40 rows) should start off-screen:\n{before}"
    );

    for _ in 0..39 {
        driver.press_named(NamedKey::Down);
    }

    let after = driver.screen();
    assert!(
        after.contains("item39"),
        "scrolling to the end should bring item39 into view:\n{after}"
    );
}

/// data_table: flipping sort direction must reorder the rendered rows, not
/// just the header's `▲`/`▼` indicator. Starting sorted by Name ascending,
/// flipping to descending reorders the visible rows and scrolls the first
/// entry out of view.
#[test]
fn data_table_flipping_sort_direction_reorders_visible_rows() {
    let mut driver = TuiDriver::new(DataTableApp::new(), 100, 20);
    let before = driver.screen();
    assert!(
        before.contains("api-gateway"),
        "ascending sort should show api-gateway first:\n{before}"
    );
    assert!(
        !before.contains("worker-batch"),
        "worker-batch (alphabetically last) should not be visible ascending:\n{before}"
    );

    driver.type_char('d'); // flip sort direction

    let after = driver.screen();
    assert!(
        after.contains("sort: Name desc"),
        "status bar should confirm the flipped sort direction:\n{after}"
    );
    assert!(
        after.contains("worker-batch"),
        "worker-batch should now be visible at the top after flipping to descending:\n{after}"
    );
    assert!(
        !after.contains("api-gateway"),
        "api-gateway should have scrolled out of view after the reorder:\n{after}"
    );
}

// ─── BottomPanelDemo: maximise layout + tab-close auto-hide ────────────────
//
// `tui_bottom_panel`'s real ShellApp is `BottomPanelDemo`, driven through
// `driver_with_shell` so the full `ShellApp -> ShellAdapter -> dispatch_event`
// path (including `BottomPanel::click`) is exercised — not a hand-built
// `BottomPanel` in isolation, which is already
// covered by `compose::bottom_panel`'s own unit tests.

/// Locate a glyph within the (first) rendered row that contains `row_anchor`.
///
/// `TuiDriver::find` always returns the *first* (top-to-bottom) row
/// matching a needle — but `BottomPanelDemo`'s own status hint text
/// ("... | ^ to maximise | ...") also contains a bare `^`/`v`, on a row
/// above the tab strip's real maximise segment. Scoping the search to the
/// row that also contains `row_anchor` (e.g. `"TERMINAL"`, unique to the
/// tab strip) disambiguates the two.
fn find_glyph_in_row_containing(screen: &str, row_anchor: &str, glyph: char) -> (f32, f32) {
    let row_idx = screen
        .lines()
        .position(|l| l.contains(row_anchor))
        .unwrap_or_else(|| panic!("no row contains {row_anchor:?}:\n{screen}"));
    let row = screen.lines().nth(row_idx).expect("row index in range");
    let col = row
        .chars()
        .position(|c| c == glyph)
        .unwrap_or_else(|| panic!("glyph {glyph:?} not found in row {row_idx} ({row:?})"));
    (col as f32 + 0.5, row_idx as f32 + 0.5)
}

#[test]
fn bottom_panel_maximise_toggle_hides_main_content_and_flips_glyph() {
    let config = BottomPanelDemo::config();
    let mut driver = driver_with_shell(BottomPanelDemo::new(), config, 100, 30);

    let before = driver.screen();
    assert!(before.contains("TERMINAL"), "terminal tab:\n{before}");
    assert!(before.contains("PROBLEMS"), "problems tab:\n{before}");
    assert!(
        before.contains("click tabs | drag resize"),
        "main content hint should be visible while docked:\n{before}"
    );
    assert!(
        before.contains(" ^ "),
        "maximise glyph starts as '^' (docked):\n{before}"
    );

    let (x, y) = find_glyph_in_row_containing(&before, "TERMINAL", '^');
    let reaction = driver.click(x, y);
    assert_eq!(reaction, Reaction::Redraw, "maximise click should redraw");

    let after_max = driver.screen();
    assert!(
        !after_max.contains("click tabs | drag resize"),
        "main content area is carved to zero height while maximised, so its hint \
         text must disappear even though the app's `last_event` state still holds \
         it:\n{after_max}"
    );
    assert!(
        after_max.contains(" v "),
        "maximise glyph should flip to 'v' once maximised:\n{after_max}"
    );
    assert!(
        after_max.contains("TERMINAL") && after_max.contains("PROBLEMS"),
        "the tab strip itself stays visible (only main content collapses):\n{after_max}"
    );

    // Toggle back — docked mode returns, and the main content row reflows
    // back to a nonzero height so the app's `last_event` (now "Maximise
    // toggled", set by the very click that maximised it) becomes visible.
    let (x2, y2) = find_glyph_in_row_containing(&after_max, "TERMINAL", 'v');
    let reaction2 = driver.click(x2, y2);
    assert_eq!(
        reaction2,
        Reaction::Redraw,
        "un-maximise click should redraw"
    );

    let after_docked = driver.screen();
    assert!(
        after_docked.contains(" ^ "),
        "maximise glyph should flip back to '^' once docked again:\n{after_docked}"
    );
    assert!(
        after_docked.contains("Maximise toggled"),
        "main content is visible again and should show the last bottom-panel \
         event:\n{after_docked}"
    );
}

#[test]
fn bottom_panel_closing_both_tabs_hides_the_panel() {
    let config = BottomPanelDemo::config();
    let mut driver = driver_with_shell(BottomPanelDemo::new(), config, 100, 30);

    assert!(
        driver.screen_contains("TERMINAL"),
        "terminal tab:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("PROBLEMS"),
        "problems tab:\n{}",
        driver.screen()
    );

    // `find` always returns the *leftmost* match, and the × close glyph
    // sits at each tab's right edge — closing the leftmost tab first and
    // re-finding after each close naturally walks TERMINAL then PROBLEMS.
    for _ in 0..2 {
        let screen = driver.screen();
        let (x, y) = driver
            .find("×")
            .unwrap_or_else(|| panic!("close glyph not painted:\n{screen}"));
        let reaction = driver.click(x, y);
        assert_eq!(reaction, Reaction::Redraw, "closing a tab should redraw");
    }

    let after = driver.screen();
    assert!(
        !after.contains("TERMINAL") && !after.contains("PROBLEMS"),
        "closing both tabs should remove them from the strip:\n{after}"
    );
    assert!(
        !after.contains('×'),
        "no tabs remain, so no close glyph should remain either:\n{after}"
    );
    // The real "hide the panel" signal: `ShellAdapter` auto-hides the
    // whole bottom-panel region once its tab list is empty, so the main
    // content column regains the full band height and the demo's
    // last-event hint ("Tab closed: bp:problems", from closing the second
    // tab) reflows back into view — it would stay hidden (as in the
    // maximise test above) if the panel weren't actually gone.
    assert!(
        after.contains("Tab closed: bp:problems"),
        "main content should be visible again (nonzero height) and show the \
         last bottom-panel event once the panel itself is hidden:\n{after}"
    );
    // Distinguish "panel hidden" from "panel visible with an empty tab
    // strip": `build_tab_bar` always emits the `^`/`v` maximise segment
    // regardless of tab count, so it would still be painted if the panel
    // stayed visible (`bottom_panel_bounds: Some(..)`) with zero tabs.
    // Its absence here proves `ShellAdapter` actually hid the whole
    // region (`bottom_panel_bounds: None`), not just emptied the strip.
    assert!(
        !after.contains(" ^ "),
        "the maximise glyph must disappear too — the whole panel region is \
         gone, not just its tabs:\n{after}"
    );
}

// ─── BottomPanelDemo: independently-gated bottom band ─────────────────────
//
// `BottomPanelDemo::config()` also registers one `BottomBand` (`band:status`)
// via `ShellConfig::with_bottom_bands` — separate from the tabbed panel
// above it. These tests exercise the real `ShellApp -> ShellAdapter ->
// ShellView::shell_layout` path so paint (the demo's `render_bottom_band` hook)
// and the runtime toggle (the demo's `s` keybinding, which drives
// `ctx.shell_mut().set_bottom_band_visible`) agree with each other.

#[test]
fn bottom_band_is_visible_by_default_and_docks_below_the_tabbed_panel() {
    let config = BottomPanelDemo::config();
    let driver = driver_with_shell(BottomPanelDemo::new(), config, 100, 30);

    let screen = driver.screen();
    assert!(
        screen.contains("STATUS: everything ok"),
        "status band should paint on the first frame:\n{screen}"
    );
    // The band's row sits below the tab strip's row.
    let tab_row = screen
        .lines()
        .position(|l| l.contains("TERMINAL"))
        .expect("tab strip row");
    let band_row = screen
        .lines()
        .position(|l| l.contains("STATUS: everything ok"))
        .expect("status band row");
    assert!(
        band_row > tab_row,
        "status band (row {band_row}) must be below the tab strip (row {tab_row}):\n{screen}"
    );
}

#[test]
fn bottom_band_s_key_toggles_visibility_independent_of_the_tabbed_panel() {
    let config = BottomPanelDemo::config();
    let mut driver = driver_with_shell(BottomPanelDemo::new(), config, 100, 30);

    assert!(driver.screen().contains("STATUS: everything ok"));

    let reaction = driver.type_char('s');
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "toggling the band should redraw"
    );
    let after_hide = driver.screen();
    assert!(
        !after_hide.contains("STATUS: everything ok"),
        "band should disappear once hidden:\n{after_hide}"
    );
    // The tabbed panel above is independent of the band's toggle — the band
    // has its own visibility gate, not a shared height control.
    assert!(
        after_hide.contains("TERMINAL") && after_hide.contains("PROBLEMS"),
        "tabbed panel must be unaffected by the band's own visibility toggle:\n{after_hide}"
    );

    let reaction2 = driver.type_char('s');
    assert_eq!(reaction2, Reaction::Redraw, "toggling back should redraw");
    let after_show = driver.screen();
    assert!(
        after_show.contains("STATUS: everything ok"),
        "band should reappear once shown again:\n{after_show}"
    );
}

// ─── FrameDemo: TabBar + ListView + StatusBar surfaces ─────────────────────

#[test]
fn frame_demo_initial_paint_renders_all_three_surfaces() {
    let driver = TuiDriver::new(FrameDemo::new(), 120, 30);
    let screen = driver.screen();

    // TabBar surface.
    assert!(screen.contains("Resources"), "tab bar:\n{screen}");
    assert!(screen.contains("YAML"), "tab bar:\n{screen}");
    assert!(screen.contains("Events"), "tab bar:\n{screen}");
    // List surface.
    assert!(screen.contains("Pods"), "list rows:\n{screen}");
    // StatusBar surface.
    assert!(screen.contains("tab:0"), "status bar:\n{screen}");
    assert!(screen.contains("sel:0"), "status bar:\n{screen}");
}

#[test]
fn frame_demo_tab_key_cycles_active_tab_through_all_three() {
    let mut driver = TuiDriver::new(FrameDemo::new(), 120, 30);

    let r1 = driver.press_named(NamedKey::Tab);
    assert_eq!(r1, Reaction::Redraw);
    assert!(
        driver.screen_contains("tab:1"),
        "first Tab should move from Resources (0) to YAML (1):\n{}",
        driver.screen()
    );

    driver.press_named(NamedKey::Tab);
    assert!(
        driver.screen_contains("tab:2"),
        "second Tab should move to Events (2):\n{}",
        driver.screen()
    );

    driver.press_named(NamedKey::Tab);
    assert!(
        driver.screen_contains("tab:0"),
        "third Tab should wrap back to Resources (0):\n{}",
        driver.screen()
    );
}

/// Clicking a list row must resolve through `FrameDemo`'s own
/// recomputed rects, not a cached hit-map.
#[test]
fn frame_demo_clicking_a_list_row_selects_it() {
    let mut driver = TuiDriver::new(FrameDemo::new(), 120, 30);
    let before = driver.screen();

    let (x, y) = driver
        .find("Services")
        .unwrap_or_else(|| panic!("'Services' row not painted:\n{before}"));
    driver.click(x, y);

    let after = driver.screen();
    assert_ne!(before, after, "clicking a row should change the screen");
    assert!(
        after.contains("hit:List(2)"),
        "clicking 'Services' (row 2) should select it via the recomputed \
         list rect:\n{after}"
    );
}

/// Clicking the tab bar must resolve through the same recomputed
/// `tab_rect`, switching the active tab.
#[test]
fn frame_demo_clicking_the_tab_bar_switches_tabs() {
    let mut driver = TuiDriver::new(FrameDemo::new(), 120, 30);
    let before = driver.screen();

    let (x, y) = driver
        .find("YAML")
        .unwrap_or_else(|| panic!("tab bar not painted:\n{before}"));
    driver.click(x, y);

    let after = driver.screen();
    assert_ne!(
        before, after,
        "clicking the tab bar should change the screen"
    );
    assert!(
        after.contains("tab:1"),
        "clicking the YAML tab should make it active via the recomputed \
         tab rect:\n{after}"
    );
    assert!(
        after.contains("hit:Tab(1)"),
        "clicking the YAML tab should report hit:Tab(1):\n{after}"
    );
}

// ─── HScrollEditor: horizontal scroll via key ──────────────────────────────

#[test]
fn hscroll_dollar_key_scrolls_visible_window_to_line_end() {
    let mut driver = TuiDriver::new(HScrollEditor::new(), 100, 10);

    let before = driver.screen();
    let before_row = before.lines().next().expect("editor row painted");
    // First 4 cells are the gutter ("   1"); content starts at column 4 and
    // at scroll_left == 0 begins with the digit-cycle line's own start.
    assert!(
        before_row[4..].starts_with("0123456789"),
        "initial view is unscrolled, starting at column 0:\n{before}"
    );

    let reaction = driver.type_char('$');
    assert_eq!(reaction, Reaction::Redraw, "'$' should redraw");

    let after = driver.screen();
    let after_row = after.lines().next().expect("editor row painted");
    assert!(
        !after_row[4..].starts_with("0123456789"),
        "'$' should scroll the visible window away from column 0 so the \
         cursor at the line's end is visible:\n{after}"
    );
    // The line is 500 chars of a repeating 0-9 digit cycle, so column 499
    // (0-indexed) — where the cursor now sits — is digit '9'. Once
    // scrolled into view it must be the rightmost visible glyph.
    assert_eq!(
        after_row.chars().last(),
        Some('9'),
        "the line's last digit ('9', at column 499) should be the rightmost \
         visible glyph once '$' scrolls it into view:\n{after}"
    );
    assert!(
        after.contains("col 500 / 500"),
        "status bar should report the cursor at column 500 of 500:\n{after}"
    );
}

// ─── MenuBarApp: open / navigate / select via AppMenu ───────────────────

#[test]
fn menu_bar_alt_f_opens_file_dropdown() {
    let mut driver = TuiDriver::new(MenuBarApp::new(), 100, 15);

    let before = driver.screen();
    assert!(
        !before.contains("New File"),
        "dropdown starts closed:\n{before}"
    );
    assert!(
        before.contains("menu closed"),
        "status bar should report no menu open initially:\n{before}"
    );

    let reaction = driver.dispatch(UiEvent::KeyPressed {
        key: Key::Char('f'),
        modifiers: Modifiers {
            alt: true,
            ..Modifiers::default()
        },
        repeat: false,
    });
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "Alt+F should open the File dropdown"
    );

    let after = driver.screen();
    assert!(after.contains("New File"), "File dropdown items:\n{after}");
    assert!(after.contains("Open File"), "File dropdown items:\n{after}");
    assert!(after.contains("Quit"), "File dropdown items:\n{after}");
    assert!(
        after.contains("menu open"),
        "status bar should report the menu is open:\n{after}"
    );
}

#[test]
fn menu_bar_down_then_enter_navigates_and_activates_open_file() {
    let mut driver = TuiDriver::new(MenuBarApp::new(), 100, 15);

    // Alt+F opens File with "New File" (index 0) initially selected.
    driver.dispatch(UiEvent::KeyPressed {
        key: Key::Char('f'),
        modifiers: Modifiers {
            alt: true,
            ..Modifiers::default()
        },
        repeat: false,
    });
    // Down navigates to "Open File" (index 1).
    let r_down = driver.press_named(NamedKey::Down);
    assert_eq!(r_down, Reaction::Redraw);
    // Enter activates the highlighted item and closes the dropdown.
    let r_enter = driver.press_named(NamedKey::Enter);
    assert_eq!(r_enter, Reaction::Redraw);

    let after = driver.screen();
    assert!(
        after.contains("last: activated: open"),
        "Down then Enter should select and activate 'Open File' (id \"open\"):\n{after}"
    );
    assert!(
        after.contains("menu closed"),
        "activating an item should close the dropdown:\n{after}"
    );
}

// ─── ToolbarApp: full press+release toggles is_active state ────────────────
//
// The existing `toolbar_click_fires_action_without_focus` test only ever
// calls `driver.click` (a bare `MouseDown`), which sets `pressed_id` but
// never reaches `ToolbarApp::dispatch` — that only fires on `MouseUp`
// (see the click-vs-drag contract in `toolbar_app.rs::handle`). It leaves
// a real gap: no driver test exercises a full press+release cycle and
// checks that the toggled `is_active` state (`filter_active`) actually
// flips. This closes it.

#[test]
fn toolbar_press_release_on_filter_toggles_is_active_state() {
    let mut driver = TuiDriver::new(ToolbarApp::new(), 120, 10);

    let (x, y) = driver
        .find("Filter")
        .unwrap_or_else(|| panic!("Filter button not painted:\n{}", driver.screen()));

    driver.mouse_down(x, y);
    let up = driver.mouse_up(x, y);
    assert_eq!(
        up,
        Reaction::Redraw,
        "release on the same button that was pressed should fire the action"
    );

    let after_on = driver.screen();
    assert!(
        after_on.contains("Filter on"),
        "a full press+release on Filter should flip filter_active to true:\n{after_on}"
    );

    // Second press+release at the button's icon glyph: clicking the exact
    // label position within `DOUBLE_CLICK_MS` would fall inside the merge
    // radius and become a `DoubleClick` instead of `MouseDown`. Clicking a
    // couple of cells over stays outside that radius while exercising the
    // same toggle path. `*` is Filter's icon in the demo (Nerd fonts off).
    let (x2, y2) = driver
        .find("*")
        .unwrap_or_else(|| panic!("Filter icon not painted:\n{after_on}"));
    driver.mouse_down(x2, y2);
    driver.mouse_up(x2, y2);
    let after_off = driver.screen();
    assert!(
        after_off.contains("Filter off"),
        "a second press+release should flip filter_active back to false:\n{after_off}"
    );
}

// ─── WideTabBarDemo: CJK tab label paints intact, q exits ──────────────────
//
// A `TabBar` with an active tab label containing a double-width (CJK) glyph.
// `TuiDriver` renders through ratatui's `TestBackend`, so this proves the
// example renders and behaves as intended under `TestBackend` — it cannot
// catch terminal-emitter bugs that the PTY smoke test catches instead.

#[test]
fn wide_tab_bar_demo_initial_screen_paints_both_tab_labels() {
    let driver = TuiDriver::new(WideTabBarDemo::new(), 100, 10);
    let screen = driver.screen();
    assert!(
        driver.screen_contains("日本語.rs"),
        "CJK tab label must render intact under TestBackend:\n{screen}"
    );
    assert!(
        driver.screen_contains("main.rs"),
        "ASCII tab label must be visible:\n{screen}"
    );
}

#[test]
fn wide_tab_bar_demo_q_exits() {
    let mut driver = TuiDriver::new(WideTabBarDemo::new(), 100, 10);
    driver.type_char('q');
    assert!(driver.exited(), "'q' should exit the wide tab bar demo");
}

/// The bar is pushed as a `Surface::Widget` and handed to the routing
/// engine through `AppLogic::frame_tree`, so clicking the ASCII tab's own
/// label must route a `TabBarEvent::TabActivated` back out as
/// `UiEvent::TabBar` and move the readout onto that tab — no coordinate
/// is hardcoded, the label is located with `find()`.
#[test]
fn wide_tab_bar_demo_clicking_a_tab_activates_it_through_the_routing_engine() {
    let mut driver = TuiDriver::new(WideTabBarDemo::new(), 100, 10);
    assert!(
        driver.screen_contains("active: tab 0"),
        "tab 0 starts active:\n{}",
        driver.screen()
    );

    let (x, y) = driver.find("2: main.rs").expect("ASCII tab label visible");
    driver.click(x, y);

    assert!(
        driver.screen_contains("active: tab 1"),
        "clicking the ASCII tab must activate it:\n{}",
        driver.screen()
    );
}

/// The same activation reached by keyboard: `TabBar::focus` is one focus
/// stop for the whole bar, so a click first gives it keyboard focus, then
/// `Right` moves `TabBarState::focused_index` onto tab 1 and `Enter`
/// activates it — `TabBar`'s `Interactive::handle`, driven through the
/// real `event -> handle -> render` path.
#[test]
fn wide_tab_bar_demo_right_then_enter_activates_the_next_tab() {
    let mut driver = TuiDriver::new(WideTabBarDemo::new(), 100, 10);
    let (x, y) = driver.find("1: 日本語.rs").expect("CJK tab label visible");
    driver.click(x, y);
    assert!(
        driver.screen_contains("active: tab 0"),
        "clicking tab 0 keeps it active:\n{}",
        driver.screen()
    );

    driver.press_named(quadraui::NamedKey::Right);
    driver.press_named(quadraui::NamedKey::Enter);
    assert!(
        driver.screen_contains("active: tab 1"),
        "Right + Enter must activate tab 1:\n{}",
        driver.screen()
    );
}

// ─── TabBarReorderDemo: press-drag-release reorders a tab ──────────────────
//
// `TabBar::handle`'s own drag state machine, driven through the real
// `event -> handle -> render` path: `TuiDriver::drag` sends a `Down` on
// one tab, a `Move` onto another (far enough to cross the drag
// threshold), and an `Up` there — which the runtime's generic pointer
// capture (armed by `TabBar`'s own `Down` arm) keeps routed to the bar
// throughout, even once the drag crosses outside its strip.

/// The demo's own tab bar id — `tab_center` needs it the same way every
/// other tab-bar driver test does (see `tab_icons_bar_id`).
fn tab_bar_reorder_demo_bar_id() -> quadraui::WidgetId {
    quadraui::WidgetId::new("tab-bar-reorder-demo:tabs")
}

#[test]
fn tab_bar_reorder_demo_initial_screen_paints_all_four_tabs_in_order() {
    let driver = TuiDriver::new(TabBarReorderDemo::new(), 100, 10);
    let screen = driver.screen();
    assert!(
        driver.screen_contains("order: one.rs, two.rs, three.rs, four.rs"),
        "all four tabs must paint in their starting order:\n{screen}"
    );
    assert!(
        driver.screen_contains("last reorder: none"),
        "no drag has happened yet:\n{screen}"
    );
}

#[test]
fn tab_bar_reorder_demo_q_exits() {
    let mut driver = TuiDriver::new(TabBarReorderDemo::new(), 100, 10);
    driver.type_char('q');
    assert!(driver.exited(), "'q' should exit the tab bar reorder demo");
}

/// A click with no movement is still a plain activation, not a reorder —
/// `TabBar`'s drag never crosses the threshold when the release lands on
/// the same point as the press.
#[test]
fn tab_bar_reorder_demo_click_with_no_drag_only_activates() {
    let mut driver = TuiDriver::new(TabBarReorderDemo::new(), 100, 10);
    let bar = tab_bar_reorder_demo_bar_id();
    let (x, y) = driver
        .tab_center(&bar, 1)
        .expect("tab 1 (two.rs) should have painted geometry");

    driver.drag(x, y, x, y);

    assert!(
        driver.screen_contains("last reorder: none"),
        "a press+release at the same point must not reorder:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("order: one.rs, two.rs, three.rs, four.rs"),
        "the tab order must be unchanged:\n{}",
        driver.screen()
    );
}

/// Dragging tab 0 past tab 2 and releasing there reorders the demo's own
/// `tabs: Vec<String>` the same way an app's real tab list would move —
/// `one.rs` ends up after `three.rs`, and the status line echoes both
/// the `TabReordered { from_index: 0, to_index: 2 }` event and the new
/// order.
#[test]
fn tab_bar_reorder_demo_drag_tab_0_past_tab_2_reorders_the_list() {
    let mut driver = TuiDriver::new(TabBarReorderDemo::new(), 100, 10);
    let bar = tab_bar_reorder_demo_bar_id();
    let (x0, y0) = driver
        .tab_center(&bar, 0)
        .expect("tab 0 (one.rs) should have painted geometry");
    let (x2, y2) = driver
        .tab_center(&bar, 2)
        .expect("tab 2 (three.rs) should have painted geometry");

    driver.drag(x0, y0, x2, y2);

    let screen = driver.screen();
    assert!(
        screen.contains("last reorder: 0 -> 2"),
        "the demo should echo the TabReordered event:\n{screen}"
    );
    assert!(
        screen.contains("order: two.rs, three.rs, one.rs, four.rs"),
        "one.rs should have moved to index 2, shifting two.rs and \
         three.rs down by one:\n{screen}"
    );
}

// ─── TabBarOverflowDemo: scroll chevrons on an overflowing strip ──────────
//
// `cell_tab_bar_layout`: a TUI tab bar that overflows its width reserves
// a column per side that has hidden tabs and paints a `‹`/`›` chevron
// into it, driven through the real `event -> handle -> render` path
// rather than calling the primitive's layout function directly.

/// A width narrow enough that all twelve `fileNN.rs` tabs (each with its
/// own close button) cannot possibly fit.
const TAB_BAR_OVERFLOW_WIDTH: u16 = 60;

#[test]
fn tab_bar_overflow_demo_initial_screen_shows_only_a_right_arrow() {
    let driver = TuiDriver::new(TabBarOverflowDemo::new(), TAB_BAR_OVERFLOW_WIDTH, 10);
    let screen = driver.screen();
    assert!(
        screen.contains('›'),
        "tabs after the active (first) one are hidden; expected a right arrow:\n{screen}"
    );
    assert!(
        !screen.contains('‹'),
        "the active tab is the first one; no left arrow is expected:\n{screen}"
    );
}

#[test]
fn tab_bar_overflow_demo_moving_active_tab_right_reveals_a_left_arrow_too() {
    let mut driver = TuiDriver::new(TabBarOverflowDemo::new(), TAB_BAR_OVERFLOW_WIDTH, 10);
    for _ in 0..5 {
        driver.press_named(quadraui::NamedKey::Right);
    }
    let screen = driver.screen();
    assert!(
        screen.contains("active: tab 6 of 12"),
        "five Right presses should land on tab index 5:\n{screen}"
    );
    assert!(
        screen.contains('‹') && screen.contains('›'),
        "tabs are hidden on both sides of the active tab; expected both arrows:\n{screen}"
    );
}

#[test]
fn tab_bar_overflow_demo_moving_to_the_last_tab_shows_only_a_left_arrow() {
    let mut driver = TuiDriver::new(TabBarOverflowDemo::new(), TAB_BAR_OVERFLOW_WIDTH, 10);
    for _ in 0..11 {
        driver.press_named(quadraui::NamedKey::Right);
    }
    let screen = driver.screen();
    assert!(
        screen.contains("active: tab 12 of 12"),
        "eleven Right presses should land on the last tab:\n{screen}"
    );
    assert!(
        screen.contains('‹'),
        "tabs before the active (last) one are hidden; expected a left arrow:\n{screen}"
    );
    assert!(
        !screen.contains('›'),
        "nothing is hidden past the last tab; no right arrow is expected:\n{screen}"
    );
}

#[test]
fn tab_bar_overflow_demo_q_exits() {
    let mut driver = TuiDriver::new(TabBarOverflowDemo::new(), TAB_BAR_OVERFLOW_WIDTH, 10);
    driver.type_char('q');
    assert!(driver.exited(), "'q' should exit the tab bar overflow demo");
}

// ─── TabIconsDemo: per-tab icon glyphs through the sidecar ─────────────────
//
// The icon sidecar's whole contract is geometric: a decorated tab must
// reserve exactly the columns it paints, on both the paint path
// (`draw_dyn`) and its no-paint twin (`layout_primitive`). These drive
// the shipping `tui_tab_icons` example through both.

/// The demo's own tab bar id — `tab_center` needs it to resolve a
/// specific tab's painted geometry (labels alone can't disambiguate).
fn tab_icons_bar_id() -> quadraui::WidgetId {
    quadraui::WidgetId::new("tab-icons-demo:tabs")
}

#[test]
fn tab_icons_demo_paints_each_glyph_before_its_label() {
    let driver = TuiDriver::new(TabIconsDemo::new(), 100, 10);
    let screen = driver.screen();
    // Icon glyph + the 1-column gap `tab_icon_cols` reserves, then the
    // label (whose own leading space is part of `TabItem::label`).
    for pair in ["R  main.rs ", "T  Cargo.toml ", "M  README.md "] {
        assert!(
            driver.screen_contains(pair),
            "expected {pair:?} — glyph, gap, then label:\n{screen}"
        );
    }
}

#[test]
fn tab_icons_demo_glyph_keeps_its_own_colour_on_an_inactive_tab() {
    let driver = TuiDriver::new(TabIconsDemo::new(), 100, 10);
    // Tab 2 ("README.md") is inactive on the initial frame; its glyph
    // must still paint in the TabIcon colour, not the tab foreground.
    let label = driver
        .find_bounds("README.md")
        .expect("inactive tab label should be painted");
    let glyph_x = label.x as u16 - 2; // glyph, then the 1-column gap
    let glyph_style = driver
        .style_at(glyph_x, label.y as u16)
        .expect("glyph cell should be inside the screen");
    let label_style = driver
        .style_at(label.x as u16, label.y as u16)
        .expect("label cell should be inside the screen");
    assert_ne!(
        glyph_style.fg,
        label_style.fg,
        "TabIcon::color must survive on an inactive tab, independent of \
         the tab's foreground:\n{}",
        driver.screen()
    );
}

#[test]
fn tab_icons_demo_toggling_the_sidecar_shifts_labels_by_the_reservation() {
    let mut driver = TuiDriver::new(TabIconsDemo::new(), 100, 10);
    let with_icons = driver
        .find_bounds("main.rs")
        .expect("label should paint with icons on");
    assert!(driver.screen_contains("icons: on"));

    driver.type_char('i');

    let without_icons = driver
        .find_bounds("main.rs")
        .expect("label should still paint with icons off");
    assert!(
        driver.screen_contains("icons: off"),
        "toggle should be reflected in the hint bar:\n{}",
        driver.screen()
    );
    assert_eq!(
        with_icons.x - without_icons.x,
        2.0,
        "an empty sidecar must give back exactly the icon reservation \
         (1-column glyph + 1-column gap):\n{}",
        driver.screen()
    );
}

#[test]
fn tab_icons_demo_clicking_a_tab_close_glyph_closes_that_tab() {
    // Round-trips paint → `layout_primitive` → handle → re-render.
    // `tab_close_center` resolves tab 2's close-glyph geometry through the
    // icon-decorated layout, same as activation clicks do — three icon
    // reservations upstream have pushed this column past where an
    // icon-blind layout would put it.
    let mut driver = TuiDriver::new(TabIconsDemo::new(), 100, 10);
    assert!(
        driver.find_bounds("README.md").is_some(),
        "tab 2's label should be painted before it is closed"
    );

    let (x, y) = driver
        .tab_close_center(&tab_icons_bar_id(), 2)
        .expect("tab 2 should have painted close-glyph geometry");
    driver.click(x, y);

    assert!(
        driver.find_bounds("README.md").is_none(),
        "clicking tab 2's close glyph should remove it from the bar:\n{}",
        driver.screen()
    );
    assert!(
        driver.find_bounds("main.rs").is_some(),
        "the other tabs should stay painted:\n{}",
        driver.screen()
    );
}

#[test]
fn tab_icons_demo_hovering_an_inactive_tab_tints_it_until_the_pointer_leaves() {
    let mut driver = TuiDriver::new(TabIconsDemo::new(), 100, 10);
    let readme = driver
        .find_bounds("README.md")
        .expect("tab 2's label should be painted");
    let bg = |d: &TuiDriver<TabIconsDemo>| {
        d.style_at(readme.x as u16, readme.y as u16)
            .expect("README.md cell")
            .bg
    };
    let resting = bg(&driver);

    driver.mouse_move(readme.x, readme.y);
    assert_ne!(bg(&driver), resting, "a hovered tab paints its hover tint");

    driver.mouse_move(0.0, 9.0);
    assert_eq!(bg(&driver), resting, "moving off restores the resting fill");
}

#[test]
fn tab_icons_demo_closing_the_active_tab_activates_the_next_one() {
    let mut driver = TuiDriver::new(TabIconsDemo::new(), 100, 10);
    // Tab 0 ("main.rs") starts active.
    let main_before = driver
        .find_bounds("main.rs")
        .expect("tab 0's label should be painted");
    let active_bg_before = driver
        .style_at(main_before.x as u16, main_before.y as u16)
        .expect("main.rs cell")
        .bg;

    let (x, y) = driver
        .tab_close_center(&tab_icons_bar_id(), 0)
        .expect("tab 0 should have painted close-glyph geometry");
    driver.click(x, y);
    // The pointer would otherwise rest on the tab that slid under it and
    // paint it hovered; move it off the bar to read the resting colour.
    driver.mouse_move(0.0, 9.0);

    assert!(
        driver.find_bounds("main.rs").is_none(),
        "closing the active tab should remove it:\n{}",
        driver.screen()
    );
    let cargo = driver
        .find_bounds("Cargo.toml")
        .expect("tab 1 should still be painted and should now be active");
    let active_bg_after = driver
        .style_at(cargo.x as u16, cargo.y as u16)
        .expect("Cargo.toml cell")
        .bg;
    assert_eq!(
        active_bg_after,
        active_bg_before,
        "the next remaining tab should become active, inheriting the \
         active background:\n{}",
        driver.screen()
    );
}

#[test]
fn tab_icons_demo_closing_a_middle_active_tab_activates_its_right_neighbour() {
    // Regression for the "always promotes the leftmost tab" bug: activate
    // the *middle* tab, close it, and assert its right neighbour — not
    // tab 0 — becomes active. `tab_icons_demo_closing_the_active_tab_activates_the_next_one`
    // only exercises closing tab 0, which is the one case where "leftmost"
    // and "right neighbour" happen to coincide.
    let mut driver = TuiDriver::new(TabIconsDemo::new(), 100, 10);
    let bar_id = tab_icons_bar_id();

    // Tab 0 ("main.rs") starts active — capture the shared "active tab"
    // background once, while it's still the one wearing it, so the
    // later assertion isn't fooled by comparing two *currently* inactive
    // tabs to each other.
    let main_before = driver
        .find_bounds("main.rs")
        .expect("tab 0's label should be painted");
    let active_bg = driver
        .style_at(main_before.x as u16, main_before.y as u16)
        .expect("main.rs cell")
        .bg;

    let (cx, cy) = driver
        .tab_center(&bar_id, 1)
        .expect("tab 1 (Cargo.toml) should have painted geometry");
    driver.click(cx, cy);
    assert!(
        driver.find_bounds("Cargo.toml").is_some(),
        "tab 1 should now be active:\n{}",
        driver.screen()
    );

    let (x, y) = driver
        .tab_close_center(&bar_id, 1)
        .expect("tab 1 should have painted close-glyph geometry");
    driver.click(x, y);
    // See the move-off in the test above.
    driver.mouse_move(0.0, 9.0);

    assert!(
        driver.find_bounds("Cargo.toml").is_none(),
        "closing tab 1 should remove it:\n{}",
        driver.screen()
    );
    let main_bg = driver
        .find_bounds("main.rs")
        .and_then(|b| driver.style_at(b.x as u16, b.y as u16))
        .expect("main.rs cell")
        .bg;
    let readme_bounds = driver
        .find_bounds("README.md")
        .expect("tab 2 should still be painted");
    let readme_bg = driver
        .style_at(readme_bounds.x as u16, readme_bounds.y as u16)
        .expect("README.md cell")
        .bg;
    assert_eq!(
        readme_bg,
        active_bg,
        "closing the active middle tab should activate its right \
         neighbour (README.md):\n{}",
        driver.screen()
    );
    assert_ne!(
        main_bg,
        active_bg,
        "the leftmost tab (main.rs) should stay inactive, not be \
         wrongly promoted:\n{}",
        driver.screen()
    );
}

#[test]
fn tab_icons_demo_closing_the_last_active_tab_activates_its_left_neighbour() {
    // Closing the *rightmost* open tab while it's active has no right
    // neighbour to promote, so it falls back to the new last tab.
    let mut driver = TuiDriver::new(TabIconsDemo::new(), 100, 10);
    let bar_id = tab_icons_bar_id();

    // Tab 0 ("main.rs") starts active — capture the shared "active tab"
    // background once, while it's still the one wearing it.
    let main_before = driver
        .find_bounds("main.rs")
        .expect("tab 0's label should be painted");
    let active_bg = driver
        .style_at(main_before.x as u16, main_before.y as u16)
        .expect("main.rs cell")
        .bg;

    let (cx, cy) = driver
        .tab_center(&bar_id, 2)
        .expect("tab 2 (README.md) should have painted geometry");
    driver.click(cx, cy);
    assert!(
        driver.find_bounds("README.md").is_some(),
        "tab 2 should now be active:\n{}",
        driver.screen()
    );

    let (x, y) = driver
        .tab_close_center(&bar_id, 2)
        .expect("tab 2 should have painted close-glyph geometry");
    driver.click(x, y);

    assert!(
        driver.find_bounds("README.md").is_none(),
        "closing tab 2 should remove it:\n{}",
        driver.screen()
    );
    let main_bounds = driver
        .find_bounds("main.rs")
        .expect("tab 0 should still be painted");
    let main_bg = driver
        .style_at(main_bounds.x as u16, main_bounds.y as u16)
        .expect("main.rs cell")
        .bg;
    let cargo_bounds = driver
        .find_bounds("Cargo.toml")
        .expect("tab 1 should still be painted and should now be active");
    let cargo_bg = driver
        .style_at(cargo_bounds.x as u16, cargo_bounds.y as u16)
        .expect("Cargo.toml cell")
        .bg;
    assert_eq!(
        cargo_bg,
        active_bg,
        "closing the active last tab should fall back to its left \
         neighbour (Cargo.toml):\n{}",
        driver.screen()
    );
    assert_ne!(
        main_bg,
        active_bg,
        "the leftmost tab (main.rs) should stay inactive, not be \
         wrongly promoted:\n{}",
        driver.screen()
    );
}

#[test]
fn tab_icons_demo_q_exits() {
    let mut driver = TuiDriver::new(TabIconsDemo::new(), 100, 10);
    driver.type_char('q');
    assert!(driver.exited(), "'q' should exit the tab icons demo");
}

// ─── TabChromeDemo: active-tab bracket framing through TabBar::chrome ───
//
// A consumer never has to bake `[`/`]` into `TabItem::label` to get bracket
// framing around the close glyph; instead use the declarative chrome path.

fn tab_chrome_bar_id() -> quadraui::WidgetId {
    quadraui::WidgetId::new("tab-chrome-demo:tabs")
}

#[test]
fn tab_chrome_demo_active_tab_is_enclosed_in_brackets() {
    let driver = TuiDriver::new(TabChromeDemo::new(), 100, 10);
    let screen = driver.screen();
    assert!(
        driver.screen_contains("[main.rs×]"),
        "active tab's label and close glyph should be enclosed in literal \
         brackets, not have '[' baked into the label string:\n{screen}"
    );
    assert!(
        !driver.screen_contains("[lib.rs"),
        "the inactive tab must not get bracket framing:\n{screen}"
    );
}

#[test]
fn tab_chrome_demo_click_on_close_glyph_closes_not_activates() {
    // Round-trips paint -> `layout_primitive` -> handle ->
    // re-render, exactly like a real consumer's click routing. If the
    // close click were mis-resolved as a tab-body click, the hint bar
    // would say "activated main.rs" instead of "closed main.rs" — and
    // the active tab would still be 0, so a same-tab activation could
    // otherwise pass unnoticed.
    let mut driver = TuiDriver::new(TabChromeDemo::new(), 100, 10);
    assert!(driver.screen_contains(" ready "));

    let (x, y) = driver
        .tab_close_center(&tab_chrome_bar_id(), 0)
        .expect("active tab should have painted close-glyph geometry");
    driver.click(x, y);

    assert!(
        driver.screen_contains(" closed main.rs "),
        "clicking the close glyph should record a close, not an activation:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("[main.rs×]"),
        "tab 0 should still be the active (bracket-framed) tab — closing \
         is a logically distinct outcome from activating:\n{}",
        driver.screen()
    );
}

#[test]
fn tab_chrome_demo_click_on_other_tab_activates_it() {
    let mut driver = TuiDriver::new(TabChromeDemo::new(), 100, 10);
    let (x, y) = driver
        .tab_center(&tab_chrome_bar_id(), 1)
        .expect("tab 1 should have painted geometry");
    driver.click(x, y);

    assert!(
        driver.screen_contains(" activated lib.rs "),
        "clicking tab 1's body should activate it:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("[lib.rs×]"),
        "tab 1 should now carry the bracket framing:\n{}",
        driver.screen()
    );
}

#[test]
fn tab_chrome_demo_q_exits() {
    let mut driver = TuiDriver::new(TabChromeDemo::new(), 100, 10);
    driver.type_char('q');
    assert!(driver.exited(), "'q' should exit the tab chrome demo");
}

/// `Right` moves keyboard focus onto tab 1 (`lib.rs`) and the composed
/// [`quadraui::TabChrome::focused_index`] paints it in reverse video —
/// the acceptance list's "focus moves with arrow keys" plus "focus-visible
/// after keyboard navigation", exercised end to end through the real
/// `event -> handle -> render` path rather than the primitive's own
/// cell-level unit test.
#[test]
fn tab_chrome_demo_right_arrow_moves_focus_and_shows_it_in_reverse_video() {
    let mut driver = TuiDriver::new(TabChromeDemo::new(), 100, 10);
    let (x, y) = driver
        .tab_center(&tab_chrome_bar_id(), 1)
        .expect("tab 1 should have painted geometry");
    let before = driver
        .style_at(x as u16, y as u16)
        .expect("lib.rs cell should be inside the screen");

    driver.press_named(quadraui::NamedKey::Right);

    assert!(
        driver.screen_contains(" focus lib.rs "),
        "Right should move keyboard focus onto tab 1:\n{}",
        driver.screen()
    );
    let after = driver
        .style_at(x as u16, y as u16)
        .expect("lib.rs cell should be inside the screen");
    assert_ne!(
        before,
        after,
        "the focused tab's fg/bg should swap once focus becomes visible:\n{}",
        driver.screen()
    );
    assert_eq!(
        (before.fg, before.bg),
        (after.bg, after.fg),
        "the swap should be a plain fg/bg reversal, not a colour change:\n{}",
        driver.screen()
    );
}

/// Clicking a tab suppresses the focus ring even though the click itself
/// also moves keyboard focus onto the clicked tab — the acceptance list's
/// "suppressed after a click", and [`quadraui::FocusTree::set_focus`]'s
/// documented convention. Compares against a driver that activates the
/// same tab purely by clicking (no prior keyboard move at all): if the
/// click truly suppresses the ring, the two end states must be visually
/// identical.
#[test]
fn tab_chrome_demo_click_suppresses_focus_visible() {
    let bar = tab_chrome_bar_id();

    let mut click_only = TuiDriver::new(TabChromeDemo::new(), 100, 10);
    let (cx, cy) = click_only
        .tab_center(&bar, 1)
        .expect("tab 1 should have painted geometry");
    click_only.click(cx, cy);
    let click_only_style = click_only
        .style_at(cx as u16, cy as u16)
        .expect("lib.rs cell should be inside the screen");

    let mut keyboard_then_click = TuiDriver::new(TabChromeDemo::new(), 100, 10);
    keyboard_then_click.press_named(quadraui::NamedKey::Right);
    let (kx, ky) = keyboard_then_click
        .tab_center(&bar, 1)
        .expect("tab 1 should have painted geometry");
    let focused_style = keyboard_then_click
        .style_at(kx as u16, ky as u16)
        .expect("lib.rs cell should be inside the screen");
    keyboard_then_click.click(kx, ky);
    let after_click_style = keyboard_then_click
        .style_at(kx as u16, ky as u16)
        .expect("lib.rs cell should be inside the screen");

    assert!(
        keyboard_then_click.screen_contains(" activated lib.rs "),
        "the click should still activate tab 1:\n{}",
        keyboard_then_click.screen()
    );
    assert_ne!(
        focused_style,
        after_click_style,
        "the click should clear the reverse-video focus ring the \
         preceding Right arrow had shown:\n{}",
        keyboard_then_click.screen()
    );
    assert_eq!(
        after_click_style,
        click_only_style,
        "a tab activated by click alone, and the same tab activated by \
         click after a keyboard focus move, must render identically — \
         the ring stays suppressed either way:\n{}",
        keyboard_then_click.screen()
    );
}

// ─── TabMnemonicsDemo: TabBar::mnemonics Alt-activation + underline ────────
//
// `TabBar::mnemonics` is the new seam `quadracalc`'s ribbon tab strip needs
// to extend `MenuBar`'s own `&`-prefix convention to tabs. These drive the
// shipping example end to end: the `&` never reaches the screen, the
// mnemonic letter paints underlined, and `Alt+<letter>` activates that tab
// through `TabBar::find_alt_target` exactly as a click on it would.

fn tab_mnemonics_bar_id() -> quadraui::WidgetId {
    quadraui::WidgetId::new("tab-mnemonics-demo:tabs")
}

fn alt_key_event(c: char) -> UiEvent {
    UiEvent::KeyPressed {
        key: Key::Char(c),
        modifiers: Modifiers {
            alt: true,
            ..Modifiers::default()
        },
        repeat: false,
    }
}

#[test]
fn tab_mnemonics_demo_strips_the_ampersand_and_underlines_the_mnemonic() {
    let driver = TuiDriver::new(TabMnemonicsDemo::new(), 100, 10);
    assert!(
        driver.screen_contains("Overview"),
        "the stripped label must still paint:\n{}",
        driver.screen()
    );
    assert!(
        !driver.screen_contains('&'.to_string().as_str()),
        "the '&' marker must never reach the screen:\n{}",
        driver.screen()
    );

    let (ox, oy) = driver
        .find("Overview")
        .expect("Overview label should have painted geometry");
    let style = driver
        .style_at(ox as u16, oy as u16)
        .expect("'O' cell should be inside the screen");
    assert!(
        style
            .modifiers
            .contains(quadraui::tui::testing::Modifier::UNDERLINED),
        "'O' (the char right after '&') must be underlined"
    );
}

#[test]
fn tab_mnemonics_demo_alt_char_activates_the_matching_tab() {
    let mut driver = TuiDriver::new(TabMnemonicsDemo::new(), 100, 10);
    driver.dispatch(alt_key_event('s'));
    assert!(
        driver.screen_contains("activated Settings"),
        "Alt+S must activate the Settings tab via find_alt_target:\n{}",
        driver.screen()
    );
}

#[test]
fn tab_mnemonics_demo_alt_char_with_no_match_is_a_no_op() {
    let mut driver = TuiDriver::new(TabMnemonicsDemo::new(), 100, 10);
    let before = driver.screen();
    driver.dispatch(alt_key_event('z'));
    assert_eq!(
        driver.screen(),
        before,
        "an unmatched Alt+char must not change the screen"
    );
}

#[test]
fn tab_mnemonics_demo_click_on_a_tab_activates_it_same_as_alt_char() {
    let bar = tab_mnemonics_bar_id();
    let mut driver = TuiDriver::new(TabMnemonicsDemo::new(), 100, 10);
    let (cx, cy) = driver
        .tab_center(&bar, 1)
        .expect("Settings tab should have painted geometry");
    driver.click(cx, cy);
    assert!(
        driver.screen_contains("activated Settings"),
        "a click on the Settings tab must activate it:\n{}",
        driver.screen()
    );
}

#[test]
fn tab_mnemonics_demo_q_exits() {
    let mut driver = TuiDriver::new(TabMnemonicsDemo::new(), 100, 10);
    let reaction = driver.type_char('q');
    assert_eq!(reaction, Reaction::Exit);
}

// ─── ActivityStyleDemo: VS-Code-style row fill through the ActivityBar
//     widget contract ──────────────────────────────────────────────────────
//
// `ActivityBarStyle::active_bg` pairs with `ActivityBar` as a sidecar to
// avoid breaking exhaustive literals. These drive the shipping example
// through the new entry point end to end. The rasteriser's fill colour is
// covered at the primitive level; this driver test proves the example itself
// (no accent glyph on screen, click activates an icon).

#[test]
fn activity_style_demo_paints_no_accent_glyph() {
    // `active_accent` is `None` throughout this demo — the row fill is the
    // only active-item indicator. `'▎'` is the glyph
    // the ActivityBar cell painter paints for a
    // *set* `active_accent`, so its total absence here is the observable
    // proxy for "zero accent-line pixels" that a text-only driver can
    // assert (the actual fill colour is a cell-background test, covered
    // at the primitive level).
    let driver = TuiDriver::new(ActivityStyleDemo::new(), 100, 10);
    assert!(
        !driver.screen_contains("▎"),
        "active_accent is None throughout this demo: zero accent-line \
         pixels expected:\n{}",
        driver.screen()
    );
    assert!(driver.screen_contains(" ready "));
}

#[test]
fn activity_style_demo_click_on_icon_activates_it() {
    let mut driver = TuiDriver::new(ActivityStyleDemo::new(), 100, 10);
    let (x, y) = driver
        .find("S")
        .unwrap_or_else(|| panic!("Search icon 'S' should be painted:\n{}", driver.screen()));
    driver.click(x, y);

    assert!(
        driver.screen_contains(" activated Search "),
        "clicking the Search icon should activate it:\n{}",
        driver.screen()
    );
}

#[test]
fn activity_style_demo_q_exits() {
    let mut driver = TuiDriver::new(ActivityStyleDemo::new(), 100, 10);
    driver.type_char('q');
    assert!(driver.exited(), "'q' should exit the activity style demo");
}

// ─── MinimapApp: braille density view + click-to-seek ─────────────────────
//
// The TUI rasteriser never shapes literal text — it packs `U+2800`-block
// braille dots — so unlike every other driver test in this file, "did the
// primitive paint" can't be asserted with `screen_contains` against the
// minimap's own content. Instead this scans the rendered screen for any
// codepoint in the braille block, and separately proves the click-to-seek
// path via the status bar's scroll-position label, which the app *does*
// paint as literal text.

#[test]
fn minimap_paints_braille_glyphs_and_status_bar_tracks_scroll() {
    let mut driver = TuiDriver::new(MinimapApp::new(), 100, 30);
    assert!(
        driver.screen_contains("Minimap demo — line 0"),
        "status bar should show the initial scroll position:\n{}",
        driver.screen()
    );

    let has_braille = driver
        .screen()
        .chars()
        .any(|c| ('\u{2800}'..='\u{28FF}').contains(&c));
    assert!(
        has_braille,
        "minimap should paint braille glyphs:\n{}",
        driver.screen()
    );

    driver.press_named(NamedKey::Down);
    driver.press_named(NamedKey::Down);
    driver.press_named(NamedKey::Down);
    assert!(
        driver.screen_contains("Minimap demo — line 3"),
        "status bar should track Down presses:\n{}",
        driver.screen()
    );
}

#[test]
fn clicking_the_minimap_seeks_the_viewport() {
    let mut driver = TuiDriver::new(MinimapApp::new(), 100, 30);
    // The minimap sits at the right edge of a 100x30 viewport (14-cell
    // wide, from y=1 to y=29 — see `MinimapApp::minimap_rect`). Clicking
    // low in that track should seek far past the top of the file.
    driver.click(98.0, 25.0);
    assert!(
        !driver.screen_contains("Minimap demo — line 0"),
        "clicking low in the minimap track should scroll away from the top:\n{}",
        driver.screen()
    );
}

#[test]
fn minimap_demo_q_exits() {
    let mut driver = TuiDriver::new(MinimapApp::new(), 100, 30);
    driver.type_char('q');
    assert!(driver.exited(), "'q' should exit the minimap demo");
}

/// `s` toggles `MinimapScale::One`/`Two`, and the status bar's scale label
/// flips with it — TUI has no font to scale, so this is a state-toggle proof.
#[test]
fn pressing_s_toggles_the_minimap_scale_label() {
    let mut driver = TuiDriver::new(MinimapApp::new(), 100, 30);
    assert!(
        driver.screen_contains("scale 1 (1x2)"),
        "default scale label should read 1 (1x2):\n{}",
        driver.screen()
    );

    driver.type_char('s');
    assert!(
        driver.screen_contains("scale 2 (2x4)"),
        "pressing s should flip the scale label to 2 (2x4):\n{}",
        driver.screen()
    );
}

/// `r` toggles `MinimapSizing::RepeatToFill`, which swaps the minimap's
/// sampled lines for a short excerpt (see `MinimapApp`'s module doc) and
/// repeat-paints it across the strip — proved here by the status bar's
/// sizing label, mirroring `pressing_s_toggles_the_minimap_scale_label`.
#[test]
fn pressing_r_toggles_the_minimap_sizing_label() {
    let mut driver = TuiDriver::new(MinimapApp::new(), 100, 30);
    assert!(
        driver.screen_contains("sizing fixed"),
        "default sizing label should read fixed:\n{}",
        driver.screen()
    );

    let has_braille = driver
        .screen()
        .chars()
        .any(|c| ('\u{2800}'..='\u{28FF}').contains(&c));
    assert!(
        has_braille,
        "minimap should still paint braille glyphs before toggling sizing:\n{}",
        driver.screen()
    );

    driver.type_char('r');
    assert!(
        driver.screen_contains("sizing repeat"),
        "pressing r should flip the sizing label to repeat:\n{}",
        driver.screen()
    );

    let has_braille_after_stretch = driver
        .screen()
        .chars()
        .any(|c| ('\u{2800}'..='\u{28FF}').contains(&c));
    assert!(
        has_braille_after_stretch,
        "minimap should still paint braille glyphs once stretched via RepeatToFill:\n{}",
        driver.screen()
    );
}

// ─── ImageApp: Image primitive + MenuBar leading icon slot ────────────────
//
// A bare `tui` build can't rasterise `examples/assets/quadra_logo.png` at
// all, so the `Image` widget paints the descriptor's `fallback_text`
// ("[Q]") instead. With the `tui-images` feature compiled in, real pixels
// are only painted on a confirmed-`TrueColor` surface, so the tests below
// pin the driver's colour depth below that to force the same fallback
// path on every build — this is the one driver test proving that
// fallback path actually reaches the screen, not just the widget's own
// cell tests. It also proves the leading-icon-slot composition end to
// end: the menu items are visible past the reserved icon width, and a
// click on the first item still lands on it.

#[test]
fn image_paints_fallback_text_left_of_the_shifted_menu_items() {
    let mut driver = TuiDriver::new(ImageApp::new(), 100, 10);
    // Pin the colour depth below `TrueColor` so this assertion holds
    // whether or not the `tui-images` feature is compiled in: with it on,
    // `emit_graphics` only paints real pixels (Kitty or the half-block
    // mosaic) on a `TrueColor` surface, so this forces the fallback-text
    // path on every build.
    driver
        .parts_mut()
        .0
        .set_color_depth(quadraui::ColorDepth::Ansi16);
    driver.render();
    assert!(
        driver.screen_contains("[Q]"),
        "TUI should paint the Image's fallback_text since it can't rasterise pixels:\n{}",
        driver.screen()
    );
    for label in ["File", "Edit", "View"] {
        assert!(
            driver.screen_contains(label),
            "menu item {label:?} should still paint past the reserved icon width:\n{}",
            driver.screen()
        );
    }
}

#[test]
fn clicking_the_first_menu_item_past_the_icon_slot_still_hits_it() {
    let mut driver = TuiDriver::new(ImageApp::new(), 100, 10);
    let (x, y) = driver
        .find("File")
        .expect("File should be painted somewhere on screen");
    driver.click(x, y);
    assert!(
        driver.screen_contains("activated: &File"),
        "clicking File's shifted position should still activate it:\n{}",
        driver.screen()
    );
}

/// Clicking the logo image reaches `ImageLayout::hit_test` — a real click,
/// not just a unit test in isolation. Uses `find_bounds`'s full-span center
/// because the clickable region is `Image::layout`'s `Contain`-fit sub-rect,
/// which on TUI (where fallback text centers in the full icon column rather
/// than the letterboxed image) only overlaps the middle of the painted glyphs.
#[test]
fn clicking_the_logo_image_activates_it() {
    let mut driver = TuiDriver::new(ImageApp::new(), 100, 10);
    // See `image_paints_fallback_text_left_of_the_shifted_menu_items`'s
    // comment: pins the fallback-text path regardless of the `tui-images`
    // feature so `find_bounds("[Q]")` below has something to find.
    driver
        .parts_mut()
        .0
        .set_color_depth(quadraui::ColorDepth::Ansi16);
    driver.render();
    let bounds = driver
        .find_bounds("[Q]")
        .expect("the '[Q]' fallback glyph should be visible");
    driver.click(
        bounds.x + bounds.width / 2.0,
        bounds.y + bounds.height / 2.0,
    );
    assert!(
        driver.screen_contains("clicked logo"),
        "clicking the logo should route through ImageLayout::hit_test:\n{}",
        driver.screen()
    );
}

#[test]
fn image_demo_q_exits() {
    let mut driver = TuiDriver::new(ImageApp::new(), 100, 10);
    driver.type_char('q');
    assert!(driver.exited(), "'q' should exit the image demo");
}

// ─── CanvasApp: the `Canvas` primitive's custom gauge ─────────────────────
//
// `Canvas` degrades on TUI: `DrawOp::Rect`/`DrawOp::TextRun` ops reach the
// screen end to end through `draw_primitive` and `layout_primitive`.

#[test]
fn canvas_demo_paints_the_initial_gauge_label() {
    let driver = TuiDriver::new(CanvasApp::new(), 100, 10);
    assert!(
        driver.screen_contains("30%"),
        "the gauge should start at 30%:\n{}",
        driver.screen()
    );
}

#[test]
fn canvas_demo_plus_key_raises_the_value() {
    let mut driver = TuiDriver::new(CanvasApp::new(), 100, 10);
    driver.type_char('+');
    assert!(
        driver.screen_contains("40%"),
        "'+' should raise the gauge from 30% to 40%:\n{}",
        driver.screen()
    );
}

#[test]
fn canvas_demo_up_arrow_raises_the_value() {
    let mut driver = TuiDriver::new(CanvasApp::new(), 100, 10);
    driver.press_named(NamedKey::Up);
    assert!(
        driver.screen_contains("40%"),
        "Up should raise the gauge from 30% to 40%, same as '+':\n{}",
        driver.screen()
    );
}

#[test]
fn canvas_demo_minus_key_lowers_the_value() {
    let mut driver = TuiDriver::new(CanvasApp::new(), 100, 10);
    driver.type_char('-');
    assert!(
        driver.screen_contains("20%"),
        "'-' should lower the gauge from 30% to 20%:\n{}",
        driver.screen()
    );
}

#[test]
fn canvas_demo_value_never_exceeds_100_or_drops_below_0() {
    let mut driver = TuiDriver::new(CanvasApp::new(), 100, 10);
    for _ in 0..20 {
        driver.type_char('+');
    }
    assert!(
        driver.screen_contains("100%"),
        "repeated '+' should clamp at 100%, not wrap or overflow:\n{}",
        driver.screen()
    );
    for _ in 0..20 {
        driver.type_char('-');
    }
    assert!(
        driver.screen_contains("0%") && !driver.screen_contains("100%"),
        "repeated '-' should clamp at 0%, not underflow (and must have actually moved off \
         100%, not just coincidentally matched its trailing \"0%\"):\n{}",
        driver.screen()
    );
}

/// Clicking inside the gauge jumps straight to that position's value —
/// the same `rect`/`layout_primitive` both `render` and this
/// handler build the canvas from, so paint and click-routing can never
/// disagree (`examples/common/canvas_app.rs`'s own doc comment). The
/// gauge spans `x` in `[1, 99)` at `y = 2` on a 100-wide viewport
/// (one-line-height margin on each side); clicking near the right edge
/// must land near 100%, near the left edge near 0%.
#[test]
fn canvas_demo_clicking_the_gauge_jumps_to_that_positions_value() {
    let mut driver = TuiDriver::new(CanvasApp::new(), 100, 10);
    driver.click(90.0, 2.0);
    assert!(
        driver.screen_contains("91%"),
        "clicking near the gauge's right edge should jump close to 100%:\n{}",
        driver.screen()
    );

    let mut driver = TuiDriver::new(CanvasApp::new(), 100, 10);
    driver.click(5.0, 2.0);
    assert!(
        driver.screen_contains("4%"),
        "clicking near the gauge's left edge should jump close to 0%:\n{}",
        driver.screen()
    );
}

/// A click outside the gauge's own row must not change the value at all
/// — `CanvasHit::Outside` is a no-op, not a clamped-in-range guess.
#[test]
fn canvas_demo_clicking_outside_the_gauge_does_not_change_the_value() {
    let mut driver = TuiDriver::new(CanvasApp::new(), 100, 10);
    driver.click(50.0, 8.0);
    assert!(
        driver.screen_contains("30%"),
        "a click outside the gauge's row should leave the value at 30%:\n{}",
        driver.screen()
    );
}

#[test]
fn canvas_demo_q_exits() {
    let mut driver = TuiDriver::new(CanvasApp::new(), 100, 10);
    driver.type_char('q');
    assert!(driver.exited(), "'q' should exit the canvas demo");
}

// ─── CanvasShapesApp: the Canvas v2 op set (Polygon/Ellipse/Arc/Bezier/
// DashedLine/StrokeRect/StyledTextRun) on a chart-style demo ───────────────
//
// Every new op degrades to the sub-cell braille grid on TUI; this just
// proves the whole `draw_primitive` round trip reaches the screen
// end to end for the new descriptor shape, same as `CanvasApp` above does
// for the original op set.

#[test]
fn canvas_shapes_demo_paints_the_status_bar_and_initial_labels() {
    let driver = TuiDriver::new(CanvasShapesApp::new(), 100, 10);
    assert!(
        driver.screen_contains("Canvas v2 shapes demo"),
        "the status bar should name the demo:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("Mon 35") && driver.screen_contains("Fri 55"),
        "the initial bar values should reach the screen through the \
         StyledTextRun labels:\n{}",
        driver.screen()
    );
}

#[test]
fn canvas_shapes_demo_r_key_randomizes_the_bar_values() {
    let mut driver = TuiDriver::new(CanvasShapesApp::new(), 100, 10);
    let before = driver.screen();
    driver.type_char('r');
    let after = driver.screen();
    assert_ne!(
        before, after,
        "'r' should redraw with new randomized bar values:\n{after}"
    );
    assert!(
        !after.contains("Mon 35") || !after.contains("Fri 55"),
        "randomizing should move at least one label off its initial value:\n{after}"
    );
}

#[test]
fn canvas_shapes_demo_q_exits() {
    let mut driver = TuiDriver::new(CanvasShapesApp::new(), 100, 10);
    driver.type_char('q');
    assert!(driver.exited(), "'q' should exit the canvas shapes demo");
}

#[test]
fn canvas_shapes_demo_escape_exits() {
    let mut driver = TuiDriver::new(CanvasShapesApp::new(), 100, 10);
    driver.press_named(NamedKey::Escape);
    assert!(driver.exited(), "Escape should exit the canvas shapes demo");
}

// ─── CanvasRegionsDemo: `Canvas::regions`/`Canvas::focusable` ─────────────
//
// `examples/common/canvas_regions_demo.rs`'s module doc names the three
// things these assertions prove end to end through
// `layout_primitive`/`CanvasLayout::region_hit_test`: click-per-
// region toggling, Tab-to-focus via a hand-rolled `AppLogic::tab_stops`,
// and a key press reaching the focused canvas. On a 100x10 viewport
// (`line_height() == 1.0` on TUI) the canvas rect is
// `Rect::new(1.0, 2.0, 98.0, 3.0)`; region A spans absolute x in
// `[1, 49)` and region B spans `[51, 99)`, both at `y` in `[2, 5)` — see
// `CanvasRegionsDemo::canvas` for the exact math. Clicks below land well
// inside each region, away from the shared boundary.

fn canvas_regions_driver() -> TuiDriver<CanvasRegionsDemo> {
    TuiDriver::new(CanvasRegionsDemo::new(), 100, 10)
}

#[test]
fn canvas_regions_demo_starts_with_both_regions_off() {
    let driver = canvas_regions_driver();
    assert!(
        driver.screen_contains("A:OFF") && driver.screen_contains("B:OFF"),
        "both regions start untoggled:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("canvas: unfocused"),
        "nothing has been Tab'd to yet:\n{}",
        driver.screen()
    );
}

#[test]
fn canvas_regions_demo_clicking_a_region_toggles_only_that_region() {
    let mut driver = canvas_regions_driver();
    driver.click(10.0, 3.0);
    assert!(
        driver.screen_contains("A:ON") && driver.screen_contains("B:OFF"),
        "clicking inside region A must toggle only A:\n{}",
        driver.screen()
    );

    driver.click(60.0, 3.0);
    assert!(
        driver.screen_contains("A:ON") && driver.screen_contains("B:ON"),
        "clicking inside region B must toggle only B, leaving A alone:\n{}",
        driver.screen()
    );

    // Clicking A again toggles it back off, independent of B.
    driver.click(10.0, 3.0);
    assert!(
        driver.screen_contains("A:OFF") && driver.screen_contains("B:ON"),
        "clicking A a second time toggles it back off:\n{}",
        driver.screen()
    );
}

#[test]
fn canvas_regions_demo_clicking_outside_both_regions_changes_nothing() {
    let mut driver = canvas_regions_driver();
    driver.click(50.0, 3.0); // the gap between A and B — `CanvasHit::Inside`.
    driver.click(50.0, 8.0); // below the canvas entirely — `CanvasHit::Outside`.
    assert!(
        driver.screen_contains("A:OFF") && driver.screen_contains("B:OFF"),
        "neither a gap click nor an outside click should toggle anything:\n{}",
        driver.screen()
    );
}

#[test]
fn canvas_regions_demo_tab_focuses_the_canvas() {
    let mut driver = canvas_regions_driver();
    driver.press_named(NamedKey::Tab);
    assert!(
        driver.screen_contains("canvas: focused"),
        "Tab must deliver `UiEvent::FocusChanged(Some(canvas_id))`:\n{}",
        driver.screen()
    );
}

#[test]
fn canvas_regions_demo_key_without_focus_does_not_reach_the_canvas() {
    // Before any Tab, `self.focused` is `None`, so Enter/Right must be
    // ordinary unclaimed key presses — nothing in the canvas changes.
    let mut driver = canvas_regions_driver();
    driver.press_named(NamedKey::Right);
    driver.press_named(NamedKey::Enter);
    assert!(
        driver.screen_contains("A:OFF") && driver.screen_contains("B:OFF"),
        "a key press must not reach the canvas until it is focused:\n{}",
        driver.screen()
    );
}

#[test]
fn canvas_regions_demo_arrow_and_enter_toggle_the_selected_region_once_focused() {
    let mut driver = canvas_regions_driver();
    driver.press_named(NamedKey::Tab); // focus the canvas.
    assert!(
        driver.screen_contains(">A:OFF"),
        "region A is selected by default, marked with a leading '>':\n{}",
        driver.screen()
    );

    driver.press_named(NamedKey::Right); // move the selection to B.
    assert!(
        driver.screen_contains(">B:OFF") && driver.screen_contains(" A:OFF"),
        "Right must move the keyboard selection from A to B:\n{}",
        driver.screen()
    );

    driver.press_named(NamedKey::Enter); // toggle the now-selected region.
    assert!(
        driver.screen_contains(">B:ON") && driver.screen_contains(" A:OFF"),
        "Enter must toggle B (the selected region), not A:\n{}",
        driver.screen()
    );
}

#[test]
fn canvas_regions_demo_q_exits() {
    let mut driver = canvas_regions_driver();
    driver.type_char('q');
    assert!(driver.exited(), "'q' should exit the canvas regions demo");
}

// ─── FloatApp: placement, edge clamping, z-order, focus ───────────────────
//
// `examples/common/float_app.rs`'s module doc names exactly what each
// assertion below proves end to end through `Backend::draw_float` +
// `ModalStack::push_with_focusable`/`top_focusable` — not just that the
// `Float` primitive's own `layout()` resolves correctly in isolation
// (covered by `primitives::float::tests`), but that a real app wired
// through the TUI runner gets the same behaviour.
//
// 40x9 viewport: six command rows (y = 0..5), two spare rows, and the
// status bar on the last row (y = 8) — short enough that the actions
// menu (height 4) opening below the last command row overflows and
// must flip above it.

#[test]
fn float_demo_hint_shows_help_and_never_steals_focus_from_the_base_list() {
    let mut driver = TuiDriver::new(FloatApp::new(), 40, 9);
    driver.type_char('?');
    assert!(
        driver.screen_contains("Up/Down move"),
        "'?' should open the which-key hint:\n{}",
        driver.screen()
    );
    // The hint is non-focusable — Down must still move the base list's
    // own cursor, landing on "Save" (index 1), not get swallowed by the
    // hint.
    driver.press_named(NamedKey::Down);
    driver.press_named(NamedKey::Enter);
    assert!(
        driver.screen_contains("last: Save"),
        "Down+Enter should have run \"Save\" — the hint must not have \
         stolen keyboard focus:\n{}",
        driver.screen()
    );
}

#[test]
fn float_demo_menu_opens_below_the_first_row() {
    let mut driver = TuiDriver::new(FloatApp::new(), 40, 9);
    driver.type_char('m');
    assert!(
        driver.screen_contains("Run now"),
        "'m' should open the actions menu:\n{}",
        driver.screen()
    );
    let (_, row_y) = driver
        .find("Open File")
        .expect("the selected row must still be painted");
    let (_, menu_y) = driver
        .find("Run now")
        .expect("the menu's first item must be painted");
    assert!(
        menu_y > row_y,
        "the menu should open below the first row (row_y={row_y}, menu_y={menu_y}):\n{}",
        driver.screen()
    );
}

#[test]
fn float_demo_menu_flips_above_the_row_near_the_bottom_of_the_list() {
    let mut driver = TuiDriver::new(FloatApp::new(), 40, 9);
    for _ in 0..5 {
        driver.press_named(NamedKey::Down);
    }
    driver.type_char('m');
    assert!(
        driver.screen_contains("Run now"),
        "'m' should open the actions menu on the last row:\n{}",
        driver.screen()
    );
    let (_, row_y) = driver
        .find("Quit")
        .expect("the selected (last) row must still be painted");
    let (_, menu_y) = driver
        .find("Run now")
        .expect("the menu's first item must be painted");
    assert!(
        menu_y < row_y,
        "near the bottom of the list the menu should flip to open above \
         the row (row_y={row_y}, menu_y={menu_y}) — `Anchor::resolve`'s \
         overflow fallback:\n{}",
        driver.screen()
    );
}

#[test]
fn float_demo_menu_keys_move_the_menus_own_cursor_while_open() {
    let mut driver = TuiDriver::new(FloatApp::new(), 70, 9);
    driver.type_char('m');
    driver.press_named(NamedKey::Down);
    driver.press_named(NamedKey::Enter);
    assert!(
        driver.screen_contains("last: Open File / Run later"),
        "Down should have moved the menu's own cursor to \"Run later\", \
         not the base list:\n{}",
        driver.screen()
    );
}

#[test]
fn float_demo_hint_opened_on_top_of_the_menu_does_not_steal_its_focus() {
    let mut driver = TuiDriver::new(FloatApp::new(), 70, 9);
    driver.type_char('m');
    driver.type_char('?');
    // Both floats visible at once — the z-order half of this test:
    // opening the hint didn't close or replace the menu.
    assert!(
        driver.screen_contains("Run now") && driver.screen_contains("Up/Down move"),
        "both floats should be open simultaneously:\n{}",
        driver.screen()
    );
    // The hint is now the topmost entry in `ModalStack` (pushed last),
    // but it's non-focusable — keyboard input must still reach the menu
    // underneath it, not fall through to the base list.
    driver.press_named(NamedKey::Down);
    driver.press_named(NamedKey::Enter);
    assert!(
        driver.screen_contains("last: Open File / Run later"),
        "the menu should still own the keyboard with the non-focusable \
         hint stacked on top of it:\n{}",
        driver.screen()
    );
}

#[test]
fn float_demo_escape_closes_the_menu_then_the_hint_then_exits() {
    let mut driver = TuiDriver::new(FloatApp::new(), 40, 9);
    driver.type_char('m');
    driver.type_char('?');
    assert!(driver.screen_contains("Run now") && driver.screen_contains("Up/Down move"));

    driver.press_named(NamedKey::Escape);
    assert!(
        !driver.screen_contains("Run now") && driver.screen_contains("Up/Down move"),
        "first Escape should close only the menu:\n{}",
        driver.screen()
    );

    driver.press_named(NamedKey::Escape);
    assert!(
        !driver.screen_contains("Up/Down move"),
        "second Escape should close the hint too:\n{}",
        driver.screen()
    );
    assert!(
        !driver.exited(),
        "no float was left open — should not have exited yet"
    );

    driver.press_named(NamedKey::Escape);
    assert!(
        driver.exited(),
        "third Escape, with nothing open, should exit"
    );
}

#[test]
fn float_demo_clicking_a_menu_item_selects_it_and_closes_the_menu() {
    let mut driver = TuiDriver::new(FloatApp::new(), 70, 9);
    driver.type_char('m');
    let (x, y) = driver
        .find("Run later")
        .expect("the menu's second item must be painted");
    driver.click(x, y);
    assert!(
        driver.screen_contains("last: Open File / Run later"),
        "clicking \"Run later\" should run it and close the menu:\n{}",
        driver.screen()
    );
    assert!(
        !driver.screen_contains("Run now"),
        "the menu should be closed after the click:\n{}",
        driver.screen()
    );
}

#[test]
fn float_demo_clicking_the_hint_dismisses_it() {
    let mut driver = TuiDriver::new(FloatApp::new(), 40, 9);
    driver.type_char('?');
    let (x, y) = driver
        .find("m = menu")
        .expect("a hint line must be painted");
    driver.click(x, y);
    assert!(
        !driver.screen_contains("Up/Down move"),
        "clicking the hint should dismiss it:\n{}",
        driver.screen()
    );
}

#[test]
fn float_demo_transparent_overlay_shows_the_command_rows_it_covers() {
    let mut driver = TuiDriver::new(FloatApp::new(), 40, 9);
    assert!(
        driver.screen_contains("Duplicate"),
        "the base list must start out visible:\n{}",
        driver.screen()
    );

    driver.type_char('t');
    assert!(
        driver.screen_contains("overlay: transparent"),
        "'t' should open the overlay banner in transparent mode:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("Duplicate"),
        "a transparent float paints no background fill, so the command \
         row under the banner's interior must still be readable:\n{}",
        driver.screen()
    );

    driver.type_char('t');
    assert!(
        driver.screen_contains("overlay: opaque"),
        "a second 't' should switch the same banner to opaque:\n{}",
        driver.screen()
    );
    assert!(
        !driver.screen_contains("Duplicate"),
        "an opaque float fills its bounds, so the command row under the \
         banner must be hidden — this is the half that proves the \
         transparent assertion above is not vacuous:\n{}",
        driver.screen()
    );

    driver.type_char('t');
    assert!(
        !driver.screen_contains("overlay:"),
        "a third 't' should close the banner:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("Duplicate"),
        "closing the banner should restore the base list:\n{}",
        driver.screen()
    );
}

#[test]
fn float_demo_transparent_overlay_keeps_its_border_and_never_steals_focus() {
    let mut driver = TuiDriver::new(FloatApp::new(), 40, 9);
    driver.type_char('t');
    let (label_x, label_y) = driver
        .find("overlay: transparent")
        .expect("the banner's label line must be painted");
    // Transparent skips the fill, not the border: the box glyphs around
    // the label are still there, one row above and one column left of
    // the content the host painted into `content_bounds`.
    assert!(
        driver.screen_contains("┌") && driver.screen_contains("┘"),
        "a transparent bordered float must still paint its border \
         glyphs:\n{}",
        driver.screen()
    );
    assert!(
        label_y > 0.0 && label_x > 0.0,
        "the label should sit inside the border inset, not at the \
         float's own origin (label at {label_x},{label_y}):\n{}",
        driver.screen()
    );

    // The banner is non-focusable — arrows still drive the base list.
    driver.press_named(NamedKey::Down);
    driver.press_named(NamedKey::Enter);
    assert!(
        driver.screen_contains("last: Save"),
        "the overlay banner must not steal the keyboard from the base \
         list:\n{}",
        driver.screen()
    );
}

#[test]
fn float_demo_clicking_the_transparent_overlay_cycles_it_to_opaque() {
    let mut driver = TuiDriver::new(FloatApp::new(), 40, 9);
    driver.type_char('t');
    let (x, y) = driver
        .find("overlay: transparent")
        .expect("the banner's label line must be painted");
    driver.click(x, y);
    assert!(
        driver.screen_contains("overlay: opaque"),
        "clicking the banner should cycle it to opaque:\n{}",
        driver.screen()
    );
}

#[test]
fn float_demo_escape_closes_the_overlay_before_exiting() {
    let mut driver = TuiDriver::new(FloatApp::new(), 40, 9);
    driver.type_char('t');
    driver.press_named(NamedKey::Escape);
    assert!(
        !driver.screen_contains("overlay:"),
        "Escape should close the overlay banner:\n{}",
        driver.screen()
    );
    assert!(
        !driver.exited(),
        "the overlay was open — Escape should have closed it, not exited"
    );
    driver.press_named(NamedKey::Escape);
    assert!(
        driver.exited(),
        "with nothing open, Escape should exit the float demo"
    );
}

#[test]
fn float_demo_q_exits() {
    let mut driver = TuiDriver::new(FloatApp::new(), 40, 9);
    driver.type_char('q');
    assert!(driver.exited(), "'q' should exit the float demo");
}

// ─── WorkspaceDemo: a `Workspace` strip inside a ShellView panel ───────────
//
// An ordered set of opaque document ids with one active, rendered through
// `TabBar` into the sidebar panel's content rect, with the active document's
// body painted by the app into the main content area. These drive the shipping
// example end-to-end through `driver_with_shell`, so the whole event →
// ShellAdapter → frame-tree routing → `Workspace` → apply path is real.
//
// Tab targets come from `tab_center` / `tab_close_center` against the
// workspace's bar id — never hardcoded columns — because every tab paints
// the same close glyph and `find()` cannot disambiguate them.

fn workspace_bar_id() -> quadraui::WidgetId {
    quadraui::WidgetId::new(workspace_demo::BAR_ID)
}

fn workspace_driver() -> TuiDriver<impl quadraui::AppLogic> {
    driver_with_shell(WorkspaceDemo::new(), WorkspaceDemo::config(), 100, 16)
}

/// Deliver `key` with Ctrl (and optionally Shift) held. `TuiDriver` has
/// `ctrl_char` but no named-key equivalent, and the workspace's cycle
/// bindings are all on named keys (Tab / PageUp / PageDown).
fn press_ctrl_named<A: quadraui::AppLogic>(driver: &mut TuiDriver<A>, key: NamedKey, shift: bool) {
    driver.dispatch(UiEvent::KeyPressed {
        key: Key::Named(key),
        modifiers: Modifiers {
            ctrl: true,
            shift,
            ..Modifiers::default()
        },
        repeat: false,
    });
}

#[test]
fn workspace_demo_paints_a_tab_per_document_and_the_active_body() {
    let driver = workspace_driver();
    let screen = driver.screen();
    for (_, label) in workspace_demo::INITIAL {
        assert!(
            driver.screen_contains(label),
            "every open document gets a tab ({label} missing):\n{screen}"
        );
    }
    assert!(
        driver.screen_contains("viewing: doc:alpha"),
        "the host paints the active document's body — the controller owns \
         no content:\n{screen}"
    );
}

#[test]
fn workspace_demo_clicking_a_tab_activates_that_document() {
    let mut driver = workspace_driver();
    let (x, y) = driver
        .tab_center(&workspace_bar_id(), 1)
        .expect("tab 1 should have painted geometry");
    driver.click(x, y);

    assert!(
        driver.screen_contains("activated doc:beta"),
        "clicking a tab body emits Activated:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("viewing: doc:beta"),
        "and the host's body follows the active document:\n{}",
        driver.screen()
    );
}

#[test]
fn workspace_demo_ctrl_tab_cycles_forward_and_wraps() {
    let mut driver = workspace_driver();
    // alpha → beta → gamma → alpha (3 documents, wrapping).
    press_ctrl_named(&mut driver, NamedKey::Tab, false);
    assert!(
        driver.screen_contains("viewing: doc:beta"),
        "Ctrl+Tab should step to the next document:\n{}",
        driver.screen()
    );
    press_ctrl_named(&mut driver, NamedKey::Tab, false);
    assert!(
        driver.screen_contains("viewing: doc:gamma"),
        "{}",
        driver.screen()
    );
    press_ctrl_named(&mut driver, NamedKey::Tab, false);
    assert!(
        driver.screen_contains("viewing: doc:alpha"),
        "Ctrl+Tab wraps past the last document:\n{}",
        driver.screen()
    );
}

#[test]
fn workspace_demo_ctrl_shift_tab_and_page_keys_step_backwards() {
    let mut driver = workspace_driver();
    press_ctrl_named(&mut driver, NamedKey::Tab, true);
    assert!(
        driver.screen_contains("viewing: doc:gamma"),
        "Ctrl+Shift+Tab wraps backwards off the first document:\n{}",
        driver.screen()
    );
    press_ctrl_named(&mut driver, NamedKey::PageUp, false);
    assert!(
        driver.screen_contains("viewing: doc:beta"),
        "Ctrl+PageUp is the same step:\n{}",
        driver.screen()
    );
    press_ctrl_named(&mut driver, NamedKey::PageDown, false);
    assert!(
        driver.screen_contains("viewing: doc:gamma"),
        "Ctrl+PageDown steps forward:\n{}",
        driver.screen()
    );
}

#[test]
fn workspace_demo_clicking_close_glyph_closes_and_activates_the_right_neighbour() {
    // The close-neighbour rule from `compose::workspace`'s module doc,
    // pinned end-to-end rather than only at the controller's own API:
    // closing the active document activates the tab that slid into its
    // index — its right-hand neighbour.
    let mut driver = workspace_driver();
    let (x, y) = driver
        .tab_center(&workspace_bar_id(), 1)
        .expect("tab 1 geometry");
    driver.click(x, y);
    assert!(driver.screen_contains("viewing: doc:beta"));

    let (x, y) = driver
        .tab_close_center(&workspace_bar_id(), 1)
        .expect("tab 1 should paint a close glyph");
    driver.click(x, y);

    assert!(
        driver.screen_contains("closed doc:beta"),
        "clicking the × must close, not merely activate:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("viewing: doc:gamma"),
        "closing the active document activates its right-hand neighbour:\n{}",
        driver.screen()
    );
    assert!(
        !driver.screen_contains("beta×"),
        "the closed document's tab is gone from the strip:\n{}",
        driver.screen()
    );
}

#[test]
fn workspace_demo_closing_the_last_document_leaves_an_empty_workspace() {
    let mut driver = workspace_driver();
    // Three closes land on nearly the same cell in quick succession, which
    // the driver's double-click detector would otherwise fold into a
    // `DoubleClick` the demo doesn't bind — turn folding off so each click
    // stays a distinct `MouseDown`.
    driver.set_double_click_folding(false);
    // Repeatedly close whatever tab 0 is until the strip is empty. Each
    // close re-lays-out the strip, so the target is re-resolved every
    // iteration instead of being captured once.
    for expected_remaining in (0..workspace_demo::INITIAL.len()).rev() {
        let (x, y) = driver
            .tab_close_center(&workspace_bar_id(), 0)
            .unwrap_or_else(|| {
                panic!(
                    "tab 0 should still be painted with {} documents left:\n{}",
                    expected_remaining + 1,
                    driver.screen()
                )
            });
        driver.click(x, y);
    }

    assert!(
        driver.screen_contains("viewing: (no documents open)"),
        "closing the last document empties the workspace instead of \
         panicking:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("closed doc:gamma"),
        "the final close still emits Closed:\n{}",
        driver.screen()
    );
    assert!(
        driver.tab_center(&workspace_bar_id(), 0).is_none(),
        "no tabs left to paint:\n{}",
        driver.screen()
    );
}

#[test]
fn workspace_demo_overflowing_strip_keeps_the_active_tab_visible() {
    // The panel is ~20 columns wide; `o` opens documents from BACKLOG
    // until the strip cannot show them all. The newly-opened document is
    // the active one, so it must be on screen on the *same* frame — the
    // scroll offset is resolved before the strip paints, not one frame
    // late (see `Workspace`'s `Primitive::layout`).
    let mut driver = workspace_driver();
    for _ in 0..workspace_demo::BACKLOG.len() {
        driver.type_char('o');
    }
    let total = workspace_demo::INITIAL.len() + workspace_demo::BACKLOG.len();
    let last = total - 1;

    assert!(
        driver.tab_center(&workspace_bar_id(), last).is_some(),
        "the active (last-opened) tab must be scrolled into view:\n{}",
        driver.screen()
    );
    assert!(
        driver.tab_center(&workspace_bar_id(), 0).is_none(),
        "…and with {total} documents in a ~20-column panel, the first tab \
         must have scrolled off — otherwise this test isn't exercising \
         overflow at all:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("viewing: doc:eta"),
        "body follows the newly-opened document:\n{}",
        driver.screen()
    );

    // Now walk back to the *first* document with Ctrl+Shift+Tab: the
    // scroll offset has to move the other way too.
    press_ctrl_named(&mut driver, NamedKey::Tab, false);
    assert!(
        driver.screen_contains("viewing: doc:alpha"),
        "Ctrl+Tab wraps from the last document to the first:\n{}",
        driver.screen()
    );
    assert!(
        driver.tab_center(&workspace_bar_id(), 0).is_some(),
        "activating the first document scrolls the strip back:\n{}",
        driver.screen()
    );
}

#[test]
fn workspace_demo_q_exits() {
    let mut driver = workspace_driver();
    driver.type_char('q');
    assert!(driver.exited(), "'q' should exit the workspace demo");
}

// ─── Preview tabs ───────────────────────────────────────────────────────
//
// `p` opens the next backlog document as the workspace's single preview;
// `m` promotes the active document explicitly. These drive the same
// `Workspace` through the shipping example, end to end.

#[test]
fn workspace_demo_p_opens_a_preview_tab_that_paints_italic() {
    use quadraui::tui::testing::Modifier;

    let mut driver = workspace_driver();
    driver.type_char('p');

    assert!(
        driver.screen_contains("opened doc:delta"),
        "p opens the next backlog document:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("viewing: doc:delta (preview)"),
        "the new tab is active and the demo's own state agrees it's the \
         preview:\n{}",
        driver.screen()
    );

    let label = driver
        .find_bounds("delta-doc")
        .expect("the preview tab's label should be painted");
    let style = driver
        .style_at(label.x as u16, label.y as u16)
        .expect("label cell should be inside the screen");
    assert!(
        style.modifiers.contains(Modifier::ITALIC),
        "TabItem::is_preview must paint italic — a driver style read, not \
         controller-state inspection: {style:?}"
    );
}

#[test]
fn workspace_demo_p_twice_replaces_the_preview_instead_of_accumulating() {
    let mut driver = workspace_driver();
    let before = workspace_demo::INITIAL.len();

    driver.type_char('p'); // preview doc:delta
    driver.type_char('p'); // preview doc:epsilon, replacing delta in place

    assert!(
        driver.screen_contains("closed doc:delta"),
        "the second p must replace, not append — the old preview closes:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("viewing: doc:epsilon (preview)"),
        "{}",
        driver.screen()
    );
    assert!(
        !driver.screen_contains("delta-doc"),
        "the first preview's tab is gone entirely, not just inactive:\n{}",
        driver.screen()
    );
    assert!(
        driver.tab_center(&workspace_bar_id(), before).is_some(),
        "exactly one extra tab beyond the original {before}, not two:\n{}",
        driver.screen()
    );
    assert!(
        driver.tab_center(&workspace_bar_id(), before + 1).is_none(),
        "…and no third tab:\n{}",
        driver.screen()
    );
}

#[test]
fn workspace_demo_clicking_the_preview_tab_promotes_it() {
    use quadraui::tui::testing::Modifier;

    let mut driver = workspace_driver();
    driver.type_char('p'); // preview doc:delta, at the strip's tail end
    let preview_idx = workspace_demo::INITIAL.len();

    let label_before = driver
        .find_bounds("delta-doc")
        .expect("preview tab label painted");
    assert!(
        driver
            .style_at(label_before.x as u16, label_before.y as u16)
            .unwrap()
            .modifiers
            .contains(Modifier::ITALIC),
        "starts italic (preview)"
    );

    let (x, y) = driver
        .tab_center(&workspace_bar_id(), preview_idx)
        .expect("preview tab should have painted geometry");
    driver.click(x, y);

    assert!(
        driver.screen_contains("promoted doc:delta"),
        "selecting the preview tab promotes it — the deliberate VS Code \
         divergence documented on `compose::workspace`:\n{}",
        driver.screen()
    );
    let label_after = driver
        .find_bounds("delta-doc")
        .expect("tab still painted after promotion");
    assert!(
        !driver
            .style_at(label_after.x as u16, label_after.y as u16)
            .unwrap()
            .modifiers
            .contains(Modifier::ITALIC),
        "promoted tab must stop painting italic — driver style read, not \
         controller-state inspection"
    );
}

#[test]
fn workspace_demo_m_promotes_the_active_document_explicitly() {
    let mut driver = workspace_driver();
    driver.type_char('p'); // active document is now the preview

    driver.type_char('m');
    assert!(
        driver.screen_contains("promoted doc:delta"),
        "m is the explicit-pin trigger:\n{}",
        driver.screen()
    );

    // A second 'm' is a no-op — already permanent, nothing to promote —
    // so the hint bar keeps the first promotion's text rather than
    // silently repeating an event that didn't happen.
    driver.type_char('m');
    assert!(
        driver.screen_contains("promoted doc:delta"),
        "no new event overwrote the hint on a no-op promote:\n{}",
        driver.screen()
    );
}

#[test]
fn workspace_demo_middle_click_closes_a_tab_without_activating_it() {
    let mut driver = workspace_driver();
    assert!(driver.screen_contains("viewing: doc:alpha"));

    let (x, y) = driver
        .tab_center(&workspace_bar_id(), 1)
        .expect("tab 1 (doc:beta) should have painted geometry");
    driver.middle_click(x, y);

    assert!(
        driver.screen_contains("closed doc:beta"),
        "middle click closes the tab under the pointer:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("viewing: doc:alpha"),
        "middle-closing a non-active tab must not disturb the active one:\n{}",
        driver.screen()
    );
    assert!(
        !driver.screen_contains("beta×"),
        "the closed document's tab is gone from the strip (the hint bar's \
         \"closed doc:beta\" text still legitimately contains \"beta\"):\n{}",
        driver.screen()
    );
}

/// The demo's strip paints through the widget contract, so the bar lands
/// in the frame's painted-layout record — the generic geometry a binding
/// layer reads, not a per-backend tab-bar cache. Asserts the record
/// agrees with what the driver clicks: the bar is what sits under tab 1's
/// center, and the sub-part there is tab 1's body (its close button one
/// glyph over, not the body).
#[test]
fn workspace_demo_strip_lands_in_the_painted_layout_record() {
    let driver = workspace_driver();
    let bar = workspace_bar_id();

    let (x, y) = driver
        .tab_center(&bar, 1)
        .expect("tab 1 should have painted geometry");
    assert_eq!(
        quadraui::primitive::painted_hit(x, y)
            .map(|(id, sub)| (id, sub.and_then(TabBarSubPart::from_sub_target))),
        Some((bar, Some(TabBarSubPart::Tab(1)))),
        "the record resolves the demo's own strip, and tab 1's body under \
         its center:\n{}",
        driver.screen()
    );

    let (cx, cy) = driver
        .tab_close_center(&bar, 1)
        .expect("tab 1 should paint a close glyph");
    assert_eq!(
        quadraui::primitive::painted_hit(cx, cy)
            .map(|(id, sub)| (id, sub.and_then(TabBarSubPart::from_sub_target))),
        Some((bar, Some(TabBarSubPart::TabClose(1)))),
        "and the close glyph resolves to the close sub-part:\n{}",
        driver.screen()
    );
}

// ── tui_focus_ring / FocusDemo ───────────────────────────────────────────
//
// The acceptance bar for the runner-owned `FocusManager`: Tab traversal is
// derived from `ScreenLayout::tab_stops`, not from an app-maintained widget
// list, and the *rendered* focus ring is what moves. These assert on the
// painted ring's position (never on hardcoded coordinates — the corner glyph
// is located with `find`), so they'd go red if the ring stopped painting, if
// the tab order stopped following geometry, or if `FocusChanged` stopped
// firing.

/// The ring's top-left corner glyph. `FocusDemo` paints no other rounded box
/// (its lists are `bordered: false`), so this glyph appears exactly once per
/// frame — and zero times while nothing is focused.
const RING_CORNER: &str = "╭";

fn focus_driver() -> TuiDriver<FocusDemo> {
    TuiDriver::new(FocusDemo::new(), 60, 12)
}

fn ring_corner(driver: &TuiDriver<FocusDemo>) -> (f32, f32) {
    driver.find(RING_CORNER).unwrap_or_else(|| {
        panic!(
            "expected a painted focus ring, found none:\n{}",
            driver.screen()
        )
    })
}

fn shift_tab(driver: &mut TuiDriver<FocusDemo>) -> Reaction {
    driver.dispatch(UiEvent::KeyPressed {
        key: Key::Named(NamedKey::Tab),
        modifiers: Modifiers {
            shift: true,
            ..Default::default()
        },
        repeat: false,
    })
}

#[test]
fn focus_demo_paints_no_ring_until_something_is_focused() {
    let driver = focus_driver();
    assert!(
        driver.find(RING_CORNER).is_none(),
        "a fresh FocusManager has `focused: None`, so no ring is painted:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("focus: none"),
        "and the app has seen no FocusChanged yet:\n{}",
        driver.screen()
    );
}

#[test]
fn focus_demo_tab_moves_the_rendered_ring_through_the_screen_layout_order() {
    let mut driver = focus_driver();

    // Stop 1: the left list — first in reading order (y=0, smallest x).
    driver.press_named(NamedKey::Tab);
    let left = ring_corner(&driver);
    assert!(
        driver.screen_contains(&format!("focus: {LEFT_ID}")),
        "UiEvent::FocusChanged carried the left list's id:\n{}",
        driver.screen()
    );

    // Stop 2: the right list — same row, larger x. The *rendered* ring
    // must have moved right, and stayed on the top row.
    driver.press_named(NamedKey::Tab);
    let right = ring_corner(&driver);
    assert!(
        right.0 > left.0 && (right.1 - left.1).abs() < f32::EPSILON,
        "ring moved right along the top row: {left:?} -> {right:?}\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains(&format!("focus: {RIGHT_ID}")),
        "{}",
        driver.screen()
    );

    // Wrap-around: the status bar takes no keyboard focus, so Tab goes
    // straight back to stop 1, at the exact same cell it started on.
    driver.press_named(NamedKey::Tab);
    assert_eq!(
        ring_corner(&driver),
        left,
        "Tab wraps from the last stop back to the first:\n{}",
        driver.screen()
    );
    assert!(
        !driver.screen_contains(&format!("focus: {STATUS_ID}")),
        "the status bar is never a tab stop:\n{}",
        driver.screen()
    );
}

#[test]
fn focus_demo_shift_tab_walks_the_ring_backwards() {
    let mut driver = focus_driver();

    // From "nothing focused", Shift+Tab lands on the *last* stop — the
    // right list, since the status bar takes no keyboard focus.
    shift_tab(&mut driver);
    let right = ring_corner(&driver);
    assert!(
        driver.screen_contains(&format!("focus: {RIGHT_ID}")),
        "{}",
        driver.screen()
    );

    shift_tab(&mut driver);
    let left = ring_corner(&driver);
    assert!(
        left.0 < right.0 && (left.1 - right.1).abs() < f32::EPSILON,
        "and again leftwards along the top row: {right:?} -> {left:?}\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains(&format!("focus: {LEFT_ID}")),
        "{}",
        driver.screen()
    );
}

#[test]
fn focus_demo_ring_overlays_without_erasing_the_focused_widget() {
    let mut driver = focus_driver();
    // The right list's rows are painted before the ring goes over it; the
    // ring is border-only, so the interior text survives.
    driver.press_named(NamedKey::Tab);
    driver.press_named(NamedKey::Tab);
    let corner = ring_corner(&driver);
    assert!(
        corner.0 > 0.0,
        "the ring is around the right-hand list, not the left one: {corner:?}\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("two"),
        "focus ring is border-only — the focused list's own content still \
         shows through:\n{}",
        driver.screen()
    );
    // The left list's interior focus echo also survives every ring paint.
    assert!(
        driver.screen_contains(&format!("focus: {RIGHT_ID}")),
        "{}",
        driver.screen()
    );
}

// ─── Three Surface::Widgets, one declaring FocusSpec::Children ────────────

/// A minimal `AppLogic` + two local `Interactive` widgets, built only to
/// drive `ScreenLayout::tab_stops()`/the runner's shared Tab-cycle through
/// three `Surface::Widget` entries built from widgets defined outside the
/// crate, complementing `FocusDemo` above, whose stops are all built-in
/// widgets.
mod three_widget_focus_demo {
    use quadraui::interactive::SubTarget;
    use quadraui::{
        A11yInfo, A11yPrimitive, AppLogic, Backend, Color, EventCx, FocusSpec, FocusStop, Handled,
        Interactive, Key, LayoutCtx, Never, PaintSurface, Primitive, Reaction, Rect, ScreenLayout,
        Surface, UiEvent, WidgetId,
    };
    use std::cell::RefCell;

    /// The three `Surface::Widget` entries both [`AppLogic::render`] and
    /// [`AppLogic::frame_tree`] need — a fresh [`ScreenLayout`] each call,
    /// since [`ScreenLayout::into_frame_tree`] consumes it.
    fn build_frame() -> ScreenLayout {
        let mut frame = ScreenLayout::new();
        frame.push(Surface::Widget {
            rect: Rect::new(0.0, 0.0, 15.0, 1.0),
            widget: Box::new(LabelWidget {
                id: WidgetId::new("widget-a"),
                label: "widget-a",
            }),
        });
        frame.push(Surface::Widget {
            rect: Rect::new(0.0, 1.0, 15.0, 1.0),
            widget: Box::new(ChildrenWidget {
                id: WidgetId::new("widget-children"),
                label: "widget-children",
            }),
        });
        frame.push(Surface::Widget {
            rect: Rect::new(0.0, 2.0, 15.0, 1.0),
            widget: Box::new(LabelWidget {
                id: WidgetId::new("widget-b"),
                label: "widget-b",
            }),
        });
        frame
    }

    /// A single-stop `Surface::Widget`: paints its own label and declares
    /// `FocusSpec::Stop`.
    #[derive(Debug, Clone)]
    pub struct LabelWidget {
        pub id: WidgetId,
        pub label: &'static str,
    }

    impl A11yPrimitive for LabelWidget {
        fn a11y_info(&self) -> A11yInfo {
            A11yInfo::default()
        }
    }

    impl Primitive for LabelWidget {
        type Layout = Rect;
        type Event = ();

        fn id(&self) -> Option<&WidgetId> {
            Some(&self.id)
        }

        fn layout(&self, _ctx: &LayoutCtx, rect: Rect) -> Rect {
            rect
        }

        fn paint(&self, layout: &Rect, surface: &mut dyn PaintSurface, _env: &quadraui::PaintEnv) {
            surface.surface_draw_text_run(*layout, self.label, Color::rgb(255, 255, 255));
        }

        fn paint_cells(
            &self,
            layout: &Rect,
            cells: &mut dyn quadraui::CellSurface,
            _env: &quadraui::PaintEnv,
        ) {
            cells.put_str_clipped(
                layout.x as u16,
                layout.y as u16,
                self.label,
                layout.width as u16,
                quadraui::CellSurfaceStyle::default(),
            );
        }
    }

    impl Interactive for LabelWidget {
        type State = ();
        type Action = Never;

        fn focus(&self) -> FocusSpec {
            FocusSpec::Stop
        }

        fn handle(
            &self,
            _state: &mut (),
            _event: &quadraui::interactive::RoutedEvent,
            _layout: &Rect,
            _cx: &mut EventCx,
        ) -> Handled<Never> {
            Handled::Ignored
        }
    }

    /// A composite `Surface::Widget` declaring two children via
    /// `FocusSpec::Children`. [`ScreenLayout::tab_stops`] must still report
    /// it as exactly one stop (see `frame.rs`'s own
    /// `widget_tab_stops_collapses_focus_spec_children_to_one_stop`), and
    /// here that has to hold up through the real runner pipeline, not just
    /// a direct `ScreenLayout` call.
    #[derive(Debug, Clone)]
    pub struct ChildrenWidget {
        pub id: WidgetId,
        pub label: &'static str,
    }

    impl A11yPrimitive for ChildrenWidget {
        fn a11y_info(&self) -> A11yInfo {
            A11yInfo::default()
        }
    }

    impl Primitive for ChildrenWidget {
        type Layout = Rect;
        type Event = ();

        fn id(&self) -> Option<&WidgetId> {
            Some(&self.id)
        }

        fn layout(&self, _ctx: &LayoutCtx, rect: Rect) -> Rect {
            rect
        }

        fn paint(&self, layout: &Rect, surface: &mut dyn PaintSurface, _env: &quadraui::PaintEnv) {
            surface.surface_draw_text_run(*layout, self.label, Color::rgb(255, 255, 255));
        }
    }

    impl Interactive for ChildrenWidget {
        type State = ();
        type Action = Never;

        fn focus(&self) -> FocusSpec {
            FocusSpec::Children(vec![
                FocusStop { sub: SubTarget(0) },
                FocusStop { sub: SubTarget(1) },
            ])
        }

        fn handle(
            &self,
            _state: &mut (),
            _event: &quadraui::interactive::RoutedEvent,
            _layout: &Rect,
            _cx: &mut EventCx,
        ) -> Handled<Never> {
            Handled::Ignored
        }
    }

    /// Three `Surface::Widget`s stacked in one column, the middle one
    /// declaring `FocusSpec::Children`. The tab order is derived from
    /// `ScreenLayout::tab_stops()` and cached at paint time, the same
    /// `AppLogic::extra_tab_stops` convention `examples/common/focus_demo.rs`
    /// documents.
    pub struct ThreeWidgetFocusDemo {
        cached_tab_stops: RefCell<Vec<(WidgetId, Rect)>>,
    }

    impl ThreeWidgetFocusDemo {
        pub fn new() -> Self {
            Self {
                cached_tab_stops: RefCell::new(Vec::new()),
            }
        }
    }

    impl AppLogic for ThreeWidgetFocusDemo {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let frame = build_frame();
            *self.cached_tab_stops.borrow_mut() = frame.tab_stops();
            frame.draw(backend);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.cached_tab_stops.borrow().clone()
        }

        fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
            match event {
                UiEvent::KeyPressed {
                    key: Key::Char('q'),
                    ..
                } => Reaction::Exit,
                _ => Reaction::Continue,
            }
        }
    }

    /// A single `Surface::Widget`, with both
    /// [`AppLogic::extra_tab_stops`] (so Tab reaches it) and
    /// [`AppLogic::frame_tree`] (so a `MouseDown` hit-tests it through the
    /// shared widget-contract routing engine's click-to-focus step) —
    /// `tab_cycled_focus_reaches_the_widget_on_the_next_key` in
    /// `runtime.rs` is the one-stop case this combination is already
    /// known sound for; [`ThreeWidgetFocusDemo`] above only needs the
    /// former.
    #[derive(Default)]
    pub struct SingleWidgetFocusDemo;

    impl SingleWidgetFocusDemo {
        pub fn new() -> Self {
            Self
        }

        fn widget_rect() -> Rect {
            Rect::new(0.0, 0.0, 15.0, 1.0)
        }

        fn widget_id() -> WidgetId {
            WidgetId::new("widget-a")
        }
    }

    impl AppLogic for SingleWidgetFocusDemo {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let mut frame = ScreenLayout::new();
            frame.push(Surface::Widget {
                rect: Self::widget_rect(),
                widget: Box::new(LabelWidget {
                    id: Self::widget_id(),
                    label: "widget-a",
                }),
            });
            frame.draw(backend);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            vec![(Self::widget_id(), Self::widget_rect())]
        }

        fn frame_tree(&self, _area: ()) -> quadraui::FrameTree {
            let mut frame = ScreenLayout::new();
            frame.push(Surface::Widget {
                rect: Self::widget_rect(),
                widget: Box::new(LabelWidget {
                    id: Self::widget_id(),
                    label: "widget-a",
                }),
            });
            frame.into_frame_tree()
        }

        fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
            match event {
                UiEvent::KeyPressed {
                    key: Key::Char('q'),
                    ..
                } => Reaction::Exit,
                _ => Reaction::Continue,
            }
        }
    }

    /// Two [`LabelWidget`]s, both tab stops and both named in
    /// [`AppLogic::frame_tree`] (so a `MouseDown` reaches the generic
    /// click-to-focus the same way [`SingleWidgetFocusDemo`] does) — the
    /// fixture `runtime::focused_stop_rect`'s painted-ring driver test
    /// needs a real focus *move* for: with only one stop, landing on the
    /// stop it already occupies isn't a change `FocusTree::focus_next`
    /// reports, so nothing re-renders between the click and the `Tab` and
    /// the test couldn't observe the ring either way.
    pub struct TwoWidgetClickFocusDemo;

    impl TwoWidgetClickFocusDemo {
        pub fn new() -> Self {
            Self
        }

        fn stops() -> [(WidgetId, Rect, &'static str); 2] {
            [
                (
                    WidgetId::new("widget-a"),
                    Rect::new(0.0, 0.0, 15.0, 1.0),
                    "widget-a",
                ),
                (
                    WidgetId::new("widget-b"),
                    Rect::new(0.0, 1.0, 15.0, 1.0),
                    "widget-b",
                ),
            ]
        }

        /// [`Self::stops`]'s widgets as a [`ScreenLayout`] — shared by
        /// [`AppLogic::render`] and [`AppLogic::frame_tree`] so the two
        /// stay the same layout by construction, not by two hand-kept
        /// copies.
        fn layout() -> ScreenLayout {
            let mut frame = ScreenLayout::new();
            for (id, rect, label) in Self::stops() {
                frame.push(Surface::Widget {
                    rect,
                    widget: Box::new(LabelWidget { id, label }),
                });
            }
            frame
        }
    }

    impl AppLogic for TwoWidgetClickFocusDemo {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            Self::layout().draw(backend);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            Self::stops()
                .into_iter()
                .map(|(id, rect, _)| (id, rect))
                .collect()
        }

        fn frame_tree(&self, _area: ()) -> quadraui::FrameTree {
            Self::layout().into_frame_tree()
        }

        fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
            match event {
                UiEvent::KeyPressed {
                    key: Key::Char('q'),
                    ..
                } => Reaction::Exit,
                // Redraw on every `FocusChanged`, matching
                // `examples/common/focus_demo.rs`'s own `AppLogic::handle` —
                // the TUI driver's `dispatch` only repaints on a
                // `Reaction::Redraw` outcome, and a `Tab` that moves focus
                // must repaint so its test can observe the ring.
                UiEvent::FocusChanged(_) => Reaction::Redraw,
                _ => Reaction::Continue,
            }
        }
    }
}

use three_widget_focus_demo::{
    SingleWidgetFocusDemo, ThreeWidgetFocusDemo, TwoWidgetClickFocusDemo,
};

fn three_widget_focus_driver() -> TuiDriver<ThreeWidgetFocusDemo> {
    TuiDriver::new(ThreeWidgetFocusDemo::new(), 20, 4)
}

fn single_widget_focus_driver() -> TuiDriver<SingleWidgetFocusDemo> {
    TuiDriver::new(SingleWidgetFocusDemo::new(), 20, 4)
}

fn two_widget_click_focus_driver() -> TuiDriver<TwoWidgetClickFocusDemo> {
    TuiDriver::new(TwoWidgetClickFocusDemo::new(), 20, 4)
}

/// Tab order across three `Surface::Widget`s, the middle one declaring
/// `FocusSpec::Children` — the runner-owned `FocusTree` must step onto it
/// as exactly one stop (not one per declared child) and leave it again on
/// the very next Tab, driven through the real `event -> handle -> render`
/// pipeline rather than calling `FocusTree` directly.
#[test]
fn three_surface_widgets_tab_order_steps_past_the_children_widget_as_one_stop() {
    let mut driver = three_widget_focus_driver();
    assert_eq!(driver.backend().focus_tree().focused_id(), None);

    driver.press_named(NamedKey::Tab);
    assert_eq!(
        driver.backend().focus_tree().focused_id(),
        Some(&quadraui::WidgetId::new("widget-a")),
        "Tab must reach the first widget:\n{}",
        driver.screen()
    );

    driver.press_named(NamedKey::Tab);
    assert_eq!(
        driver.backend().focus_tree().focused_id(),
        Some(&quadraui::WidgetId::new("widget-children")),
        "Tab must reach the Children widget as a single stop:\n{}",
        driver.screen()
    );

    driver.press_named(NamedKey::Tab);
    assert_eq!(
        driver.backend().focus_tree().focused_id(),
        Some(&quadraui::WidgetId::new("widget-b")),
        "Tab must leave the Children widget on the very next press:\n{}",
        driver.screen()
    );

    driver.press_named(NamedKey::Tab);
    assert_eq!(
        driver.backend().focus_tree().focused_id(),
        Some(&quadraui::WidgetId::new("widget-a")),
        "Tab must wrap back to the first widget:\n{}",
        driver.screen()
    );
}

/// `is_focus_visible` on the runner-owned `FocusTree`, driven through the
/// real `event -> handle -> render` pipeline rather than calling
/// `FocusTree` directly: a keyboard `Tab` lands on a widget with the ring
/// visible, and a subsequent `MouseDown` landing on that same widget's
/// rect (`route_widget_pointer_down`'s generic click-to-focus) clears it,
/// matching the VS Code convention [`FocusTree::set_focus`] documents.
#[test]
fn tab_shows_the_focus_ring_and_a_click_on_the_focused_widget_hides_it() {
    let mut driver = single_widget_focus_driver();
    assert!(
        !driver.backend().focus_tree().is_focus_visible(),
        "nothing focused yet, so the ring isn't visible:\n{}",
        driver.screen()
    );

    driver.press_named(NamedKey::Tab);
    assert_eq!(
        driver.backend().focus_tree().focused_id(),
        Some(&quadraui::WidgetId::new("widget-a")),
        "Tab must reach the first widget:\n{}",
        driver.screen()
    );
    assert!(
        driver.backend().focus_tree().is_focus_visible(),
        "a keyboard Tab marks the ring focus-visible:\n{}",
        driver.screen()
    );

    // widget-a's rect is `Rect::new(0.0, 0.0, 15.0, 1.0)`; click inside it.
    driver.click(1.0, 0.0);
    assert_eq!(
        driver.backend().focus_tree().focused_id(),
        Some(&quadraui::WidgetId::new("widget-a")),
        "the click landed on the already-focused widget, so focus stays put:\n{}",
        driver.screen()
    );
    assert!(
        !driver.backend().focus_tree().is_focus_visible(),
        "a mouse click hides the ring even though focus didn't move:\n{}",
        driver.screen()
    );
}

/// The painted counterpart of the `is_focus_visible` state assertions
/// above: a mouse click on a focusable widget must not actually paint the
/// focus ring, and a subsequent keyboard `Tab` must. Each widget's rect is
/// exactly one row tall, so `draw_focus_ring`'s `h == 1` case rasterises
/// the TUI ring as an underline across the row rather than a box —
/// `style_at` reads that modifier directly, the same way
/// `tab_mnemonics_demo_strips_the_ampersand_and_underlines_the_mnemonic`
/// reads a mnemonic underline.
#[test]
fn click_focuses_without_painting_the_ring_but_tab_does() {
    use quadraui::tui::testing::Modifier;

    let mut driver = two_widget_click_focus_driver();

    driver.click(1.0, 0.0);
    assert_eq!(
        driver.backend().focus_tree().focused_id(),
        Some(&quadraui::WidgetId::new("widget-a")),
        "the click must focus widget-a:\n{}",
        driver.screen()
    );
    let after_click = driver
        .style_at(1, 0)
        .expect("widget-a's cell is inside the screen");
    assert!(
        !after_click.modifiers.contains(Modifier::UNDERLINED),
        "a mouse click must not paint the focus ring:\n{}",
        driver.screen()
    );

    // Tab moves focus on to widget-b — a real change, so this frame
    // actually repaints, unlike the single-stop case where Tab lands back
    // on the same stop and nothing re-renders.
    driver.press_named(NamedKey::Tab);
    assert_eq!(
        driver.backend().focus_tree().focused_id(),
        Some(&quadraui::WidgetId::new("widget-b")),
        "Tab must move focus to widget-b:\n{}",
        driver.screen()
    );
    let after_tab = driver
        .style_at(1, 1)
        .expect("widget-b's cell is inside the screen");
    assert!(
        after_tab.modifiers.contains(Modifier::UNDERLINED),
        "a keyboard Tab must paint the focus ring:\n{}",
        driver.screen()
    );
}

// ─── TextDisplayWrapDemo: long lines wrap instead of truncating ─────────────

#[test]
fn text_display_wrap_demo_wraps_the_long_line_instead_of_truncating_it() {
    // Before wrapping was added, `TAIL_MARKER` (the last word of the
    // deliberately-too-wide line) could never be painted here — the line
    // was cut off at the right edge. It's now reachable because
    // `TextDisplay` word-wraps the line onto continuation rows.
    let driver = TuiDriver::new(TextDisplayWrapDemo::new(), 40, 20);
    let screen = driver.screen();
    assert!(
        driver.screen_contains(TAIL_MARKER),
        "long line's tail word must be painted (wrapped), not truncated:\n{screen}"
    );
    // The continuation-row marker itself must be painted too — a wrapped
    // row must not read as an unrelated new line.
    assert!(
        driver.screen_contains("\u{21B3}"),
        "wrapped continuation rows must carry the ↳ marker:\n{screen}"
    );
    assert!(
        driver.screen_contains("A short line follows."),
        "the line after the wrapped one still renders normally:\n{screen}"
    );
}

#[test]
fn text_display_wrap_demo_pressing_q_exits() {
    let mut driver = TuiDriver::new(TextDisplayWrapDemo::new(), 40, 20);
    assert!(!driver.exited());
    driver.type_char('q');
    assert!(driver.exited(), "'q' should make the app exit");
}

/// `Backend::draw_command_line_selection` actually paints a highlight through
/// the real example app. Before this was added, the selection rect was computed
/// but nothing consumed it. `find` locates the painted word and `style_at`
/// reads back its actual cell background before and after toggling.
#[test]
fn command_line_selection_demo_toggles_the_highlight_on_the_painted_word() {
    let mut driver = TuiDriver::new(CommandLineSelectionDemo::new(), 60, 10);

    let screen = driver.screen();
    assert!(
        driver.screen_contains(":select-me"),
        "the demo command line should paint its text:\n{screen}"
    );
    assert!(
        driver.screen_contains("selection OFF"),
        "the demo should start with the selection off:\n{screen}"
    );

    let (x, y) = driver
        .find("select-me")
        .unwrap_or_else(|| panic!("'select-me' must be visible:\n{screen}"));
    let bg_before = driver
        .style_at(x as u16, y as u16)
        .expect("'select-me' cell should be inside the screen")
        .bg;

    driver.type_char('s');
    assert!(
        driver.screen_contains("selection ON"),
        "'s' should toggle the hint to ON:\n{}",
        driver.screen()
    );

    let bg_after = driver
        .style_at(x as u16, y as u16)
        .expect("'select-me' cell should be inside the screen")
        .bg;
    assert_ne!(
        bg_before, bg_after,
        "toggling selection on should repaint the word's cell background \
         with the selection highlight colour"
    );

    driver.type_char('s');
    assert!(
        driver.screen_contains("selection OFF"),
        "'s' should toggle back to OFF:\n{}",
        driver.screen()
    );
    let bg_restored = driver
        .style_at(x as u16, y as u16)
        .expect("'select-me' cell should be inside the screen")
        .bg;
    assert_eq!(
        bg_restored, bg_before,
        "toggling selection back off should restore the plain background"
    );
}

#[test]
fn command_line_selection_demo_pressing_q_exits() {
    let mut driver = TuiDriver::new(CommandLineSelectionDemo::new(), 60, 10);
    assert!(!driver.exited());
    driver.type_char('q');
    assert!(driver.exited(), "'q' should make the app exit");
}

/// Opening a context menu with the resolved `Custom` style paints it and makes
/// it hit-testable — clicking an item delivers `UiEvent::ContextMenuItemActivated`
/// with the right id. `TuiBackend` has no `native_menu` capability, so `Auto`
/// (the default) already resolves to `Custom` here.
#[test]
fn context_menu_style_demo_click_activates_item() {
    let mut driver = TuiDriver::new(ContextMenuStyleDemo::new(), 60, 12);
    assert!(
        driver.screen_contains("effective=custom"),
        "TUI has no native_menu capability, so Auto must resolve Custom:\n{}",
        driver.screen()
    );

    driver.right_click(10.0, 4.0);
    let screen = driver.screen();
    assert!(
        driver.screen_contains("Copy"),
        "right-click should paint the context menu:\n{screen}"
    );

    let (x, y) = driver
        .find("Copy")
        .unwrap_or_else(|| panic!("'Copy' must be visible after right-click:\n{screen}"));
    driver.click(x, y);

    assert!(
        driver.screen_contains("Last action: ctx.copy"),
        "clicking Copy should deliver ContextMenuItemActivated(ctx.copy):\n{}",
        driver.screen()
    );
    assert!(
        !driver.screen_contains("Cut"),
        "the menu should close after activation:\n{}",
        driver.screen()
    );
}

/// The "Copy" item's `ContextMenuItem::icon` paints its resolved glyph in
/// the row's leading gutter column — `TuiDriver` defaults to nerd fonts
/// off, so that's the icon's plain-text fallback (`Icon::codicon("files",
/// "C")`'s `C`). Because the menu carries an icon, every row reserves a
/// 2-cell gutter (glyph + one blank gap cell), so the glyph sits one
/// blank cell left of the label rather than running straight into it.
#[test]
fn context_menu_style_demo_copy_item_shows_icon_glyph() {
    let mut driver = TuiDriver::new(ContextMenuStyleDemo::new(), 60, 12);
    driver.right_click(10.0, 4.0);
    let screen = driver.screen();
    assert!(
        screen.contains("C Copy"),
        "the icon's fallback glyph should sit one blank cell left of \"Copy\":\n{screen}"
    );
    assert!(
        !screen.contains("CCopy"),
        "the icon glyph must not run directly into the label with no gap:\n{screen}"
    );
}

/// Escape dismisses the painted menu and delivers
/// `UiEvent::ContextMenuDismissed` without activating anything.
#[test]
fn context_menu_style_demo_escape_dismisses() {
    let mut driver = TuiDriver::new(ContextMenuStyleDemo::new(), 60, 12);
    driver.right_click(10.0, 4.0);
    assert!(driver.screen_contains("Copy"));

    driver.press_named(NamedKey::Escape);
    assert!(
        !driver.screen_contains("Copy"),
        "Escape should dismiss the painted menu:\n{}",
        driver.screen()
    );
    assert!(
        !driver.screen_contains("Last action"),
        "dismissal must not report an activated action:\n{}",
        driver.screen()
    );
}

/// "More..." carries a nested `submenu`: hovering its row opens the child
/// popup pulled right of the parent, and clicking a nested leaf activates
/// it (reporting that leaf's own `WidgetId`, not the parent's).
#[test]
fn context_menu_style_demo_submenu_opens_on_hover_and_activates_leaf() {
    let mut driver = TuiDriver::new(ContextMenuStyleDemo::new(), 80, 14);
    driver.right_click(5.0, 4.0);
    let (mx, my) = driver
        .find("More...")
        .unwrap_or_else(|| panic!("root menu must paint 'More...':\n{}", driver.screen()));

    driver.mouse_move(mx, my);
    let screen = driver.screen();
    assert!(
        screen.contains("Duplicate") && screen.contains("Rename"),
        "hovering 'More...' must open its submenu:\n{screen}"
    );

    let parent_bounds = driver
        .find_bounds("More...")
        .expect("'More...' is still painted");
    let child_bounds = driver
        .find_bounds("Duplicate")
        .expect("'Duplicate' is painted");
    assert!(
        child_bounds.x > parent_bounds.x,
        "the child popup should pull right of the parent by default:\n{screen}"
    );

    let (dx, dy) = driver.find("Duplicate").expect("'Duplicate' is painted");
    driver.click(dx, dy);
    assert!(
        driver.screen_contains("Last action: ctx.more.duplicate"),
        "clicking the nested leaf must report its own id, not the parent's:\n{}",
        driver.screen()
    );
    assert!(
        !driver.screen_contains("Duplicate"),
        "activation must close the whole stack:\n{}",
        driver.screen()
    );
}

/// Near the viewport's right edge the child popup has no room to pull
/// right, so it flips to the parent's left edge instead — the same
/// `ContextMenuLayout::submenu_anchor` rule `AppMenu`'s menu-bar
/// submenus use.
#[test]
fn context_menu_style_demo_submenu_flips_left_near_right_edge() {
    let mut driver = TuiDriver::new(ContextMenuStyleDemo::new(), 60, 14);
    driver.right_click(34.0, 4.0);
    let (mx, my) = driver
        .find("More...")
        .unwrap_or_else(|| panic!("root menu must paint 'More...':\n{}", driver.screen()));

    driver.mouse_move(mx, my);
    let screen = driver.screen();
    assert!(
        screen.contains("Duplicate"),
        "hovering 'More...' must open its submenu:\n{screen}"
    );

    let parent_bounds = driver
        .find_bounds("More...")
        .expect("'More...' is still painted");
    let child_bounds = driver
        .find_bounds("Duplicate")
        .expect("'Duplicate' is painted");
    assert!(
        child_bounds.x < parent_bounds.x,
        "near the right edge the child popup must flip to the parent's left:\n{screen}"
    );
}

/// The example shows switching `MenuStyle` at runtime via
/// `Backend::set_menu_style` — `m` cycles the requested style even though
/// TUI's effective style stays `custom` throughout (no native_menu capability).
#[test]
fn context_menu_style_demo_m_cycles_requested_style() {
    let mut driver = TuiDriver::new(ContextMenuStyleDemo::new(), 60, 12);
    assert!(driver.screen_contains("style=Auto"));

    driver.type_char('m');
    assert!(
        driver.screen_contains("style=Native"),
        "'m' should cycle Auto -> Native:\n{}",
        driver.screen()
    );
    assert!(driver.screen_contains("effective=custom"));

    driver.type_char('m');
    assert!(
        driver.screen_contains("style=Custom"),
        "'m' should cycle Native -> Custom:\n{}",
        driver.screen()
    );
    assert!(driver.screen_contains("effective=custom"));

    driver.type_char('m');
    assert!(
        driver.screen_contains("style=Auto"),
        "'m' should cycle Custom -> Auto:\n{}",
        driver.screen()
    );
}

// ─── ContextMenuAnchorDemo: rect-anchored menu clears its own trigger ──────

/// Clicking the "Top" trigger (flush against the viewport's top row,
/// plenty of room underneath) opens its menu `Below`. The painted popup's
/// border ring must sit flush against the trigger's own bottom edge
/// rather than overlapping it — the trigger's label stays visible.
#[test]
fn context_menu_anchor_demo_top_trigger_menu_does_not_cover_it() {
    let mut driver = TuiDriver::new(ContextMenuAnchorDemo::new(), 40, 10);
    let top_row_before = driver
        .screen()
        .lines()
        .next()
        .expect("a 10-row screen has a row 0")
        .to_string();
    assert!(top_row_before.contains("Top"), "{top_row_before}");

    let (x, y) = driver
        .find("Top")
        .unwrap_or_else(|| panic!("the Top trigger must be visible:\n{}", driver.screen()));
    driver.click(x, y);

    let screen = driver.screen();
    assert!(
        driver.screen_contains("Cut"),
        "clicking the trigger should open the menu:\n{screen}"
    );
    // Compare the trigger's own row verbatim rather than just re-finding
    // "Top" on screen: a row-0 ring edge would still leave "Top" matchable
    // elsewhere if the flip logic put the menu anywhere but directly below,
    // so only an unchanged row 0 proves the ring never painted over it.
    let top_row_after = screen.lines().next().expect("a 10-row screen has a row 0");
    assert_eq!(
        top_row_before, top_row_after,
        "the Top trigger's own row must stay pixel-for-pixel unchanged once its \
         menu is open, not be covered by the menu's border ring:\n{screen}"
    );
}

/// Clicking the "Bottom" trigger (flush against the viewport's last row,
/// no room underneath) opens its menu `Below`, which auto-flips `Above`.
/// The painted popup's border ring must sit flush against the trigger's
/// own top edge rather than overlapping it — the trigger's label stays
/// visible.
#[test]
fn context_menu_anchor_demo_bottom_trigger_menu_does_not_cover_it() {
    let mut driver = TuiDriver::new(ContextMenuAnchorDemo::new(), 40, 10);
    let bottom_row_before = driver
        .screen()
        .lines()
        .nth(9)
        .expect("a 10-row screen has a row 9")
        .to_string();
    assert!(bottom_row_before.contains("Bottom"), "{bottom_row_before}");

    let (x, y) = driver
        .find("Bottom")
        .unwrap_or_else(|| panic!("the Bottom trigger must be visible:\n{}", driver.screen()));
    driver.click(x, y);

    let screen = driver.screen();
    assert!(
        driver.screen_contains("Cut"),
        "clicking the trigger should open the menu:\n{screen}"
    );
    // Compare the trigger's own row verbatim, not just re-find "Bottom" on
    // screen — only an unchanged row 9 proves the flipped-Above ring never
    // painted over it.
    let bottom_row_after = screen.lines().nth(9).expect("a 10-row screen has a row 9");
    assert_eq!(
        bottom_row_before, bottom_row_after,
        "the Bottom trigger's own row must stay pixel-for-pixel unchanged once its \
         flipped-Above menu is open, not be covered by the menu's border ring:\n{screen}"
    );
}

// ─── StatusBarPriorityDemo: cursor segment survives a dirty width squeeze
// ────────────────────────────────────────────────────────────────────────

#[test]
fn status_bar_priority_demo_initial_screen_shows_every_segment() {
    let driver = TuiDriver::new(StatusBarPriorityDemo::new(), 90, 5);
    let screen = driver.screen();
    assert!(driver.screen_contains("Ln 1, Col 1"), "{screen}");
    assert!(driver.screen_contains("Spaces: 4"), "{screen}");
}

#[test]
fn status_bar_priority_demo_dirty_drops_low_priority_not_cursor() {
    let mut driver = TuiDriver::new(StatusBarPriorityDemo::new(), 90, 5);
    driver.type_char('d');
    let screen = driver.screen();
    assert!(
        driver.screen_contains("Ln 1, Col 1"),
        "cursor-position segment (right_segments' last, highest-priority \
         entry) must keep painting once the left segment grows:\n{screen}"
    );
    assert!(
        !driver.screen_contains("Spaces: 4"),
        "the lowest-priority right segment should be the one dropped to \
         make room:\n{screen}"
    );
}

#[test]
fn status_bar_priority_demo_dirty_left_segment_ends_in_an_ellipsis() {
    let mut driver = TuiDriver::new(StatusBarPriorityDemo::new(), 90, 5);
    driver.type_char('d');
    let screen = driver.screen();
    let bar = screen
        .lines()
        .find(|line| line.contains("NORMAL"))
        .unwrap_or_else(|| panic!("status bar row should paint:\n{screen}"))
        .to_string();

    // "dirty" grows the left segment past the space the right group
    // leaves it, so it is squeezed into what remains and the overflow is
    // marked with a single ellipsis rather than cut mid-word.
    let left = bar
        .split_once("Ln 1, Col 1")
        .map(|(before, _)| before)
        .unwrap_or_else(|| panic!("cursor segment should paint:\n{screen}"));
    assert!(
        left.trim_end().ends_with('…'),
        "an overflowing left segment should end in an ellipsis, got \
         {:?}:\n{screen}",
        left.trim_end()
    );
    assert_eq!(
        bar.chars().filter(|c| *c == '…').count(),
        1,
        "exactly one ellipsis marks the truncation point:\n{screen}"
    );
}

#[test]
fn status_bar_priority_demo_undirty_left_segment_has_no_ellipsis() {
    let mut driver = TuiDriver::new(StatusBarPriorityDemo::new(), 90, 5);
    driver.type_char('d');
    driver.type_char('d');
    let screen = driver.screen();
    assert!(
        driver.screen_contains("NORMAL"),
        "the short left segment should paint in full:\n{screen}"
    );
    assert!(
        !screen.contains('…'),
        "a left segment that fits must not be ellipsized:\n{screen}"
    );
    assert!(
        driver.screen_contains("Spaces: 4"),
        "every right segment returns once the squeeze is lifted:\n{screen}"
    );
}

#[test]
fn status_bar_priority_demo_pressing_q_exits() {
    let mut driver = TuiDriver::new(StatusBarPriorityDemo::new(), 90, 5);
    assert!(!driver.exited());
    driver.type_char('q');
    assert!(driver.exited(), "'q' should make the app exit");
}

// ─── 1D packing ────────────────────────────────────────────────────────────
//
// `ShellView`, `Form` and `Toolbar` each pack their items along one axis.
// The three tests below assert the *packing* each primitive is responsible
// for — item order, adjacency, cumulative row offsets, band carve — in
// terms the screen reveals.
//
// They are deliberately written against painted text and relative offsets
// (`find_bounds` deltas, the column a divider lands on) rather than a
// full-screen byte snapshot: a snapshot pins absolute cell coordinates and,
// with its expected art spanning source lines, would also be hostage to
// whatever line endings the checkout happens to use.

/// The whole screen row that contains `needle`, as painted.
///
/// Panics if `needle` isn't on screen, or if it appears on more than one
/// row — an ambiguous needle would silently assert against the wrong row.
fn row_containing(screen: &str, needle: &str) -> String {
    let hits: Vec<&str> = screen.lines().filter(|l| l.contains(needle)).collect();
    assert_eq!(
        hits.len(),
        1,
        "expected exactly one row containing {needle:?}, found {}:\n{screen}",
        hits.len()
    );
    hits[0].to_string()
}

/// `(x, y, width)` of each needle's painted bounds, in the order given.
///
/// Panics naming the first needle that isn't on screen.
fn bounds_of<A: quadraui::AppLogic>(
    driver: &TuiDriver<A>,
    needles: &[&str],
) -> Vec<(f32, f32, f32)> {
    needles
        .iter()
        .map(|needle| {
            let b = driver
                .find_bounds(needle)
                .unwrap_or_else(|| panic!("{needle:?} not on screen:\n{}", driver.screen()));
            (b.x, b.y, b.width)
        })
        .collect()
}

/// Assert `items` sit on one row, in the given order, without overlapping.
fn assert_packed_in_one_row(items: &[(f32, f32, f32)], labels: &[&str]) {
    for (pair, names) in items.windows(2).zip(labels.windows(2)) {
        let (lx, ly, lw) = pair[0];
        let (rx, ry, _) = pair[1];
        assert_eq!(
            ly, ry,
            "{:?} and {:?} must pack onto the same row",
            names[0], names[1]
        );
        assert!(
            lx + lw <= rx,
            "{:?} (x={lx}, w={lw}) must end before {:?} starts (x={rx})",
            names[0],
            names[1]
        );
    }
}

#[test]
fn toolbar_items_pack_left_to_right_in_one_row() {
    let driver = TuiDriver::new(ToolbarApp::new(), 120, 10);
    let screen = driver.screen();

    // The bar row shows every item packed flush, in declaration order,
    // with the group separators between groups. `Toolbar::layout` decides
    // each item's left edge, so any packing drift rewrites this row.
    assert_eq!(
        row_containing(&screen, "Continue").trim_end(),
        "[ ▶ Continue (1) ][ ⏸ Pause (2) ] │[ * Filter (3) ][ % Reset (4) ] │[ Debug ][  Left  │  Right  ] running"
    );

    let labels = [
        "Continue", "Pause", "Filter", "Reset", "Debug", "Left", "Right",
    ];
    assert_packed_in_one_row(&bounds_of(&driver, &labels), &labels);
}

#[test]
fn appshell_chrome_bands_carve_left_to_right() {
    let config = AppShellDemo::config();
    let mut driver = driver_with_shell(AppShellDemo::new(), config, 100, 30);
    driver.render();
    let screen = driver.screen();

    // The activity-bar separator is one band edge in the horizontal carve,
    // so it lands on one column for the full height of the band — a
    // shifted carve on any row would split this set.
    let divider_columns: Vec<usize> = screen
        .lines()
        .filter_map(|line| line.chars().position(|c| c == '│'))
        .collect();
    assert!(
        divider_columns.len() >= 20,
        "divider should paint down the band, saw {} rows:\n{screen}",
        divider_columns.len()
    );
    let divider_x = divider_columns[0];
    assert!(
        divider_columns.iter().all(|&c| c == divider_x),
        "divider column must be the same on every row, saw {divider_columns:?}:\n{screen}"
    );

    // Bands run left to right: activity bar, separator, sidebar, main area.
    let [(activity_x, _, _), (explorer_x, _, _), (main_x, _, _)] =
        bounds_of(&driver, &["E", "EXPLORER", "Tab=focus bar"])[..]
    else {
        unreachable!("bounds_of returns one entry per needle")
    };
    assert!(
        activity_x < divider_x as f32,
        "activity bar (x={activity_x}) sits left of the separator (x={divider_x})"
    );
    assert!(
        explorer_x > divider_x as f32,
        "sidebar header (x={explorer_x}) sits right of the separator (x={divider_x})"
    );
    assert!(
        main_x > explorer_x,
        "main area (x={main_x}) sits right of the sidebar header (x={explorer_x})"
    );

    // The sidebar band's width is what bounds its content, so the demo's
    // placeholder text stops at the band edge rather than running under
    // the main area — and it ends in an ellipsis, filling the band right
    // up to that edge rather than being cut mid-word.
    assert_eq!(
        row_containing(&screen, "(sidebar content").trim_end(),
        " S │ (sidebar content h…"
    );
}

#[test]
fn form_fields_stack_and_group_items_pack() {
    let driver = TuiDriver::new(FormGroupsApp::new(), 100, 20);
    let screen = driver.screen();

    // Each field's top edge is the running sum of the heights above it:
    // the two-row Find field (label + options), then the two-row Replace
    // field (label + button row), then Scope.
    let [(_, find_y, _), (_, replace_y, _), (_, scope_y, _)] =
        bounds_of(&driver, &["Find ", "Replace ", "Scope"])[..]
    else {
        unreachable!("bounds_of returns one entry per needle")
    };
    assert_eq!(
        replace_y - find_y,
        2.0,
        "Replace field stacks two rows below Find (Find is label + options)"
    );
    assert_eq!(
        scope_y - replace_y,
        2.0,
        "Scope field stacks two rows below Replace (Replace is label + buttons)"
    );

    // Items inside a `ToggleGroup` / `ButtonRow` pack left-to-right with
    // the field's own gap, which is the other half of `Form`'s packing.
    // "Scope" sits in the shared `Left` label column, sized to the
    // widest label in the form ("Replace"), so it is padded out before
    // the toolbar items begin.
    assert_eq!(
        row_containing(&screen, "Workspace").trim(),
        "Scope   [ Workspace ][ File ][ Selection ]"
    );
    assert_eq!(
        row_containing(&screen, "Find Next").trim(),
        "[Find Next] [Replace] [Replace All]"
    );

    let toggles = ["Workspace", "File", "Selection"];
    assert_packed_in_one_row(&bounds_of(&driver, &toggles), &toggles);
    let buttons = ["Find Next", "Replace]", "Replace All"];
    assert_packed_in_one_row(&bounds_of(&driver, &buttons), &buttons);
}

// ─── SubmenuApp: context menu chrome stays on-screen ────────────────────────

/// Right-clicking low in a short terminal makes the context menu clamp
/// against the top of its surface. The menu's box border is painted one
/// cell *outside* the item region, so the surface the layout is anchored
/// in has to reserve room for it (the widget contract's border-inset
/// viewport) —
/// otherwise the first entry lands on row 0 and the top border has
/// nowhere to go.
#[test]
fn submenu_app_context_menu_keeps_top_border_when_clamped_to_top() {
    let mut driver = TuiDriver::new(SubmenuApp::new(), 60, 5);
    driver.right_click(6.0, 3.0);
    let screen = driver.screen();

    let cut = driver
        .find_bounds("Cut")
        .unwrap_or_else(|| panic!("right-click must paint the context menu:\n{screen}"));
    assert!(
        cut.y >= 1.0,
        "the first entry may not occupy row 0 — the border needs that row:\n{screen}"
    );

    let border_row = row_containing(&screen, "┌");
    assert_eq!(
        border_row,
        screen
            .lines()
            .nth(cut.y as usize - 1)
            .expect("the row above the first entry is inside the buffer"),
        "the top border must be the row directly above the first entry:\n{screen}"
    );
    assert!(
        matches!((border_row.find('┌'), border_row.rfind('┐')), (Some(l), Some(r)) if r > l),
        "the top border must close on both corners:\n{screen}"
    );

    // Paint and hit-test still agree on the clamped layout: the entry
    // that renders first is the one that activates.
    let (x, y) = driver.find("Cut").expect("'Cut' is painted");
    driver.click(x, y);
    assert!(
        driver.screen_contains("activated: cut"),
        "clicking the first entry must activate it:\n{}",
        driver.screen()
    );
}

/// A nested level is laid out by the rasteriser, not the app, so it gets
/// the same reservation: opening `Refactor` against the top of a short
/// terminal keeps the child popup's own top border on-screen, and its
/// leaf still activates.
#[test]
fn submenu_app_nested_level_keeps_its_border_and_activates_leaf() {
    let mut driver = TuiDriver::new(SubmenuApp::new(), 60, 8);
    driver.right_click(4.0, 5.0);
    let (rx, ry) = driver
        .find("Refactor")
        .unwrap_or_else(|| panic!("root menu must paint:\n{}", driver.screen()));
    driver.click(rx, ry);

    let screen = driver.screen();
    assert!(
        screen.contains("Rename") && screen.contains("Extract"),
        "clicking a parent entry must open its submenu:\n{screen}"
    );
    let rename = driver.find_bounds("Rename").expect("'Rename' is painted");
    assert!(
        rename.y >= 1.0,
        "the child's first entry may not occupy row 0:\n{screen}"
    );
    let child_border = screen
        .lines()
        .nth(rename.y as usize - 1)
        .expect("the row above the child's first entry is inside the buffer");
    assert!(
        matches!((child_border.find('┌'), child_border.rfind('┐')), (Some(l), Some(r)) if r > l),
        "the child popup's top border must be fully on-screen:\n{screen}"
    );

    let (x, y) = driver.find("Rename").expect("'Rename' is painted");
    driver.click(x, y);
    assert!(
        driver.screen_contains("activated: rename"),
        "clicking the nested leaf must activate it:\n{}",
        driver.screen()
    );
    assert!(
        !driver.screen_contains("Cut"),
        "activating a leaf must close every level:\n{}",
        driver.screen()
    );
}

#[test]
fn form_label_placement_top_label_sits_above_its_value() {
    let driver = TuiDriver::new(FormLabelPlacementApp::new(), 100, 20);

    // `label_position: Top` on "Role": the label and its value share a
    // column but sit on consecutive rows, label first.
    let label = driver.find_bounds("Role").expect("'Role' label is painted");
    let value = driver
        .find_bounds("Operator")
        .expect("'Operator' value is painted");
    assert_eq!(
        label.x,
        value.x,
        "a Top label and its value should share a column:\n{}",
        driver.screen()
    );
    assert_eq!(
        value.y,
        label.y + 1.0,
        "a Top label's value should render on the row directly below it:\n{}",
        driver.screen()
    );
}

#[test]
fn form_label_placement_hidden_label_omits_text_but_keeps_the_value() {
    let driver = TuiDriver::new(FormLabelPlacementApp::new(), 100, 20);

    // `label_position: Hidden` on "Internal key": the label text never
    // appears, but its value still renders.
    assert!(
        !driver.screen_contains("Internal key"),
        "a Hidden label's text must not be painted:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("xk-9f21"),
        "a Hidden label's value must still be painted:\n{}",
        driver.screen()
    );
}

#[test]
fn form_label_placement_aligned_label_column_shares_a_right_edge() {
    let driver = TuiDriver::new(FormLabelPlacementApp::new(), 100, 20);

    // "ID" and "Owner" both use the form-level default `label_position:
    // Left` + `label_align: End` + `label_width: None`, which sizes the
    // shared column to the widest `Left` label: their label text should
    // end flush against the same right edge, even though "ID" and "Owner"
    // are different lengths.
    let id_label = driver.find_bounds("ID").expect("'ID' label is painted");
    let owner_label = driver
        .find_bounds("Owner")
        .expect("'Owner' label is painted");
    assert_eq!(
        id_label.x + id_label.width,
        owner_label.x + owner_label.width,
        "End-aligned labels sharing a label_width column should end at the \
         same x:\n{}",
        driver.screen()
    );
}

#[test]
fn form_label_placement_tab_order_follows_tab_index_not_declaration_order() {
    let mut driver = TuiDriver::new(FormLabelPlacementApp::new(), 100, 20);

    // Declaration order is "Role, ID, Owner, Notes, Internal key", but
    // `tab_index` makes it "ID"(0) → "Owner"(1) → "Role"(2) → "Notes"(3) →
    // "Internal key"(4). Initial focus is "ID" (tab_index 0); one `Tab`
    // press must land on "Owner" (tab_index 1), not "Role" (declared right
    // after "ID").
    driver.press_named(quadraui::NamedKey::Tab);

    assert!(
        driver.screen_contains("focus → owner"),
        "Tab from the tab_index-0 field should move to the tab_index-1 \
         field (\"owner\"), not the next-declared field (\"role\"):\n{}",
        driver.screen()
    );
}

/// With nerd fonts on (the demo's default), rows paint the bundled
/// codicon glyph — a non-ASCII PUA codepoint — rather than the plain
/// fallback text, and every row label is still visible.
#[test]
fn codicon_tree_paints_glyphs_when_nerd_fonts_on() {
    let driver = TuiDriver::new(CodiconTreeDemo::new(), 40, 10);
    assert!(driver.app().nerd_fonts_enabled());
    let screen = driver.screen();
    for label in ["quadraui", "src", "types.rs", "Cargo.toml", "README.md"] {
        assert!(
            screen.contains(label),
            "row label {label:?} should be visible:\n{screen}"
        );
    }
    assert!(
        !screen.contains("DIR") && !screen.contains("TOML") && !screen.contains("MD"),
        "nerd-fonts-on should paint codicon glyphs, not the ASCII fallbacks:\n{screen}"
    );
    // The positive case: the bundled "folder" and "file-code" codepoints
    // actually appear, rather than this test only ever being able to
    // fail loudly if `Icon::resolve`'s glyph side regressed to an empty
    // string instead of the fallback.
    assert!(
        screen.contains('\u{ea83}'),
        "root-folder/folder rows should paint the \"folder\" codicon glyph:\n{screen}"
    );
    assert!(
        screen.contains('\u{eae9}'),
        "src file rows should paint the \"file-code\" codicon glyph:\n{screen}"
    );
}

/// `n` toggles nerd fonts off: the same rows now paint each icon's
/// plain-text fallback instead of the codicon glyph — the TUI-degrades
/// path every `Icon` goes through (see `Icon::resolve`'s doc).
#[test]
fn codicon_tree_falls_back_to_plain_text_when_nerd_fonts_off() {
    let mut driver = TuiDriver::new(CodiconTreeDemo::new(), 40, 10);
    driver.type_char('n');
    assert!(!driver.app().nerd_fonts_enabled());

    let screen = driver.screen();
    assert!(
        screen.contains("DIR"),
        "folder rows should fall back to the \"DIR\" text:\n{screen}"
    );
    assert!(
        screen.contains("RS"),
        "file-code rows should fall back to the \"RS\" text:\n{screen}"
    );
    for label in ["quadraui", "src", "types.rs", "Cargo.toml", "README.md"] {
        assert!(
            screen.contains(label),
            "row label {label:?} should still be visible:\n{screen}"
        );
    }
}

// ─── FormSpacingApp: FormSpacing (padding/item_gap) + RowAlign ─────────
//
// `FormSpacing::padding` (2.0) insets the whole form; the footer
// `ButtonRow`'s `row_align: Some(RowAlign::End)` pushes "Cancel"/"OK"
// flush against the (padded) row's right edge instead of the left,
// like every other `ButtonRow` demo in this crate.

#[test]
fn form_spacing_padding_insets_a_plain_field_on_every_edge() {
    let driver = TuiDriver::new(FormSpacingApp::new(), 40, 10);
    let name = driver
        .find_bounds("Name")
        .expect("the Name label is painted");
    // Row 0: 2 rows of top padding. Column: 2 cells of left padding plus
    // the form's own universal 1-cell label margin (see
    // `tui_form_control_width`'s unpadded demo, where the same label
    // starts at column 1).
    assert_eq!(
        (name.x, name.y),
        (3.0, 2.0),
        "Name label should sit 2 rows down and 3 columns in (2 padding + 1 margin):\n{}",
        driver.screen()
    );
}

#[test]
fn form_spacing_padding_insets_the_control_columns_right_edge_too() {
    let driver = TuiDriver::new(FormSpacingApp::new(), 40, 10);
    let row = driver
        .screen()
        .lines()
        .nth(2)
        .unwrap_or_default()
        .to_string();
    // The Name/Email text inputs stretch to the row's right edge
    // (`ControlWidth::Fill`, the default) — with 2 cells of right
    // padding, that edge is column 37 (width 40, minus 2 padding,
    // minus 1 for the closing `]` itself), not column 39.
    assert_eq!(
        row.chars().nth(37),
        Some(']'),
        "Fill's box should close 2 cells short of the unpadded right edge:\n{}",
        driver.screen()
    );
    assert_eq!(
        row.chars().nth(38),
        Some(' '),
        "the 2 padding columns themselves should be blank:\n{}",
        driver.screen()
    );
}

#[test]
fn form_spacing_row_align_end_pushes_the_button_row_to_the_padded_right_edge() {
    let driver = TuiDriver::new(FormSpacingApp::new(), 40, 10);
    let ok = driver
        .find_bounds("[OK]")
        .expect("the OK button is painted");
    // Right content edge is column 38 (width 40 minus 2 padding); "[OK]"
    // is 4 cells wide, so it starts at 34.
    assert_eq!(
        ok.x + ok.width,
        38.0,
        "OK's button box should be flush with the padded right edge:\n{}",
        driver.screen()
    );
    let cancel = driver
        .find_bounds("[Cancel]")
        .expect("the Cancel button is painted");
    assert!(
        cancel.x < ok.x,
        "Cancel should still sit to the left of OK:\n{}",
        driver.screen()
    );
}

// ─── GridApp: 2x3 dashboard via resolve_grid_tracks ─────────────────────────

#[test]
fn grid_initial_screen_paints_all_six_tiles_and_hint() {
    let driver = TuiDriver::new(GridApp::new(), 100, 24);
    let screen = driver.screen();
    for label in [
        "CPU 42%",
        "Memory 61%",
        "Disk 78%",
        "Network 12%",
        "Requests 230/s",
        "Errors 3",
    ] {
        assert!(driver.screen_contains(label), "tile:\n{screen}");
    }
    assert!(driver.screen_contains("Enter=activate"), "hint:\n{screen}");
}

#[test]
fn grid_tiles_tile_into_two_rows_of_three_columns_with_no_hardcoded_coordinates() {
    // Every assertion below is relative to another tile's own painted
    // position — never a literal row/column number — so this proves the
    // `resolve_grid_tracks` arrangement itself, not a coincidence of one
    // particular viewport size.
    let driver = TuiDriver::new(GridApp::new(), 100, 24);
    let screen = driver.screen();
    let bounds = |needle: &str| {
        driver
            .find_bounds(needle)
            .unwrap_or_else(|| panic!("{needle:?} not painted:\n{screen}"))
    };

    let cpu = bounds("CPU 42%");
    let memory = bounds("Memory 61%");
    let disk = bounds("Disk 78%");
    let network = bounds("Network 12%");
    let requests = bounds("Requests 230/s");
    let errors = bounds("Errors 3");

    // Row 0 (CPU/Memory/Disk) shares one y, left-to-right in that order;
    // row 1 (Network/Requests/Errors) shares a different, lower y, in
    // the same left-to-right order.
    assert_eq!(cpu.y, memory.y, "row 0 should share one y:\n{screen}");
    assert_eq!(memory.y, disk.y, "row 0 should share one y:\n{screen}");
    assert_eq!(network.y, requests.y, "row 1 should share one y:\n{screen}");
    assert_eq!(requests.y, errors.y, "row 1 should share one y:\n{screen}");
    assert!(
        cpu.y < network.y,
        "row 0 should paint above row 1:\n{screen}"
    );
    assert!(
        cpu.x < memory.x && memory.x < disk.x,
        "row 0 should run left-to-right CPU, Memory, Disk:\n{screen}"
    );
    assert!(
        network.x < requests.x && requests.x < errors.x,
        "row 1 should run left-to-right Network, Requests, Errors:\n{screen}"
    );

    // Each column's left edge lines up across both rows — the whole
    // point of `resolve_grid_tracks` resolving columns independently of
    // rows.
    assert_eq!(cpu.x, network.x, "column 0 should line up:\n{screen}");
    assert_eq!(memory.x, requests.x, "column 1 should line up:\n{screen}");
    assert_eq!(disk.x, errors.x, "column 2 should line up:\n{screen}");

    // All three columns are an equal-weight `GridTrack::Weight(1.0)`, so
    // the pitch between adjacent column left edges should match within a
    // cell (TUI snaps fractional column widths to whole cells, so a
    // 100-wide viewport split three ways can be off by one) — catches a
    // track-math regression that a plain left-to-right ordering
    // assertion would not.
    let pitch_a = memory.x - cpu.x;
    let pitch_b = disk.x - memory.x;
    assert!(
        (pitch_a - pitch_b).abs() <= 1.0,
        "equal-weight columns should have near-equal pitch (got {pitch_a} vs {pitch_b}):\n{screen}"
    );
}

#[test]
fn grid_pressing_left_at_col0_and_up_at_row0_do_not_wrap() {
    // The focused tile starts at index 0 (row 0, col 0): `Left`/`Up`
    // there must clamp in place, not wrap to the opposite edge.
    let mut driver = TuiDriver::new(GridApp::new(), 100, 24);
    driver.press_named(NamedKey::Left);
    driver.press_named(NamedKey::Up);
    driver.press_named(NamedKey::Enter);
    assert!(
        driver.screen_contains("Activated CPU 42%"),
        "Left/Up at the top-left tile should clamp, not wrap, leaving CPU focused:\n{}",
        driver.screen()
    );
}

#[test]
fn grid_pressing_right_at_last_column_does_not_wrap_to_next_row() {
    // Index 2 (row 0, col 2, the last column) must clamp `Right` in
    // place rather than wrapping into row 1's first column.
    let mut driver = TuiDriver::new(GridApp::new(), 100, 24);
    driver.press_named(NamedKey::Right);
    driver.press_named(NamedKey::Right);
    driver.press_named(NamedKey::Right);
    driver.press_named(NamedKey::Enter);
    assert!(
        driver.screen_contains("Activated Disk 78%"),
        "Right should clamp at the last column, not wrap to the next row:\n{}",
        driver.screen()
    );
}

#[test]
fn grid_pressing_right_then_enter_activates_the_second_tile() {
    let mut driver = TuiDriver::new(GridApp::new(), 100, 24);
    driver.press_named(NamedKey::Right);
    driver.press_named(NamedKey::Enter);
    assert!(
        driver.screen_contains("Activated Memory 61%"),
        "Right then Enter should activate the Memory tile:\n{}",
        driver.screen()
    );
}

#[test]
fn grid_pressing_down_then_enter_activates_the_fourth_tile() {
    let mut driver = TuiDriver::new(GridApp::new(), 100, 24);
    driver.press_named(NamedKey::Down);
    driver.press_named(NamedKey::Enter);
    assert!(
        driver.screen_contains("Activated Network 12%"),
        "Down then Enter should activate the Network tile (row 1, same column):\n{}",
        driver.screen()
    );
}

#[test]
fn grid_clicking_a_tile_focuses_and_activates_it() {
    let mut driver = TuiDriver::new(GridApp::new(), 100, 24);
    let before = driver.screen();
    let (x, y) = driver
        .find("Errors 3")
        .unwrap_or_else(|| panic!("Errors tile not painted:\n{before}"));
    driver.click(x, y);
    let after = driver.screen();
    assert_ne!(before, after, "clicking a tile should change the screen");
    assert!(
        after.contains("Activated Errors 3"),
        "clicking the Errors tile should activate it:\n{after}"
    );
}

#[test]
fn grid_pressing_q_exits() {
    let mut driver = TuiDriver::new(GridApp::new(), 100, 24);
    assert!(!driver.exited());
    driver.type_char('q');
    assert!(driver.exited(), "'q' should make the app exit");
}

// ── tui_cell_grid: CellGrid ─────────────────────────────────

/// Shift held on its own — `CellGrid::handle` reads it to extend the
/// selection rather than move the cursor.
fn shift_only() -> Modifiers {
    Modifiers {
        shift: true,
        ..Modifiers::default()
    }
}

fn ctrl_only() -> Modifiers {
    Modifiers {
        ctrl: true,
        ..Modifiers::default()
    }
}

fn press_with(driver: &mut TuiDriver<CellGridDemo>, key: NamedKey, modifiers: Modifiers) {
    driver.dispatch(UiEvent::KeyPressed {
        key: Key::Named(key),
        modifiers,
        repeat: false,
    });
}

#[test]
fn cell_grid_initial_screen_shows_the_frozen_header_row_and_region_column() {
    let driver = TuiDriver::new(CellGridDemo::new(), 100, 20);
    let screen = driver.screen();
    assert!(
        driver.screen_contains("Region"),
        "frozen corner cell should name the frozen column:\n{screen}"
    );
    assert!(
        driver.screen_contains("Q1 2024"),
        "frozen header row should paint its metric names:\n{screen}"
    );
    assert!(
        driver.screen_contains("North 1"),
        "first body row's frozen region cell should be visible:\n{screen}"
    );
    assert!(
        driver.screen_contains("Sel A1 (1 cell)"),
        "status bar should report the initial single-cell cursor in A1 notation:\n{screen}"
    );
}

/// The demo's sheet opts into both of `CellGrid`'s visual aids, so its
/// body paints `│` column separators at the visible column boundaries
/// and tints alternating body rows — neither of which may cost a cell
/// its own text.
#[test]
fn cell_grid_demo_paints_column_separators_and_zebra_striped_body_rows() {
    let driver = TuiDriver::new(CellGridDemo::new(), 100, 20);
    let screen = driver.screen();

    // "North 1" is the first body row (absolute row 1, striped);
    // "South 2" is the next one down (absolute row 2, plain).
    let (_, striped_y) = driver
        .find("North 1")
        .unwrap_or_else(|| panic!("first body row is visible:\n{screen}"));
    let (_, plain_y) = driver
        .find("South 2")
        .unwrap_or_else(|| panic!("second body row is visible:\n{screen}"));
    // A scrolled body column, located by its own frozen header label
    // rather than a hardcoded x.
    let (col_x, _) = driver
        .find("Q1 2024")
        .unwrap_or_else(|| panic!("the first scrolled column's header is visible:\n{screen}"));

    let dividers = |y: f32| {
        driver
            .styled_row(y as u16)
            .into_iter()
            .filter(|(ch, _)| *ch == '│')
            .count()
    };
    assert!(
        dividers(striped_y) >= 3,
        "a body row should carry the frozen-pane divider plus a separator per visible column, \
         got {}:\n{screen}",
        dividers(striped_y)
    );
    assert!(
        dividers(plain_y) >= 3,
        "every body row carries the separators, not just the striped ones:\n{screen}"
    );

    let bg_at = |x: f32, y: f32| {
        driver
            .style_at(x as u16, y as u16)
            .expect("probed cell is on screen")
            .bg
    };
    assert_ne!(
        bg_at(col_x, striped_y),
        bg_at(col_x, plain_y),
        "an odd body row should carry a zebra tint the even row below it does not:\n{screen}"
    );

    // The separators narrow the text, never swallow it: the body row's
    // own value still reads in full.
    assert!(
        driver.screen_contains("$321"),
        "body row 1's first scrolled cell should still paint its whole value:\n{screen}"
    );
}

#[test]
fn cell_grid_arrows_move_the_cursor_and_shift_arrows_extend_the_range() {
    let mut driver = TuiDriver::new(CellGridDemo::new(), 100, 20);
    press_with(&mut driver, NamedKey::Down, Modifiers::default());
    press_with(&mut driver, NamedKey::Right, Modifiers::default());
    let moved = driver.screen();
    assert!(
        moved.contains("Sel B2 (1 cell, sum 321)"),
        "Down then Right should leave a single-cell cursor at B2:\n{moved}"
    );

    press_with(&mut driver, NamedKey::Down, shift_only());
    press_with(&mut driver, NamedKey::Right, shift_only());
    let extended = driver.screen();
    assert!(
        extended.contains("Sel B2:C3 (4 cells, sum 1926)"),
        "Shift+Down then Shift+Right should extend B2 into the 2x2 range B2:C3, and the \
         status bar should sum its 4 numeric cells (321 + 342 + 621 + 642):\n{extended}"
    );
}

#[test]
fn cell_grid_tab_and_enter_walk_the_row_and_column_without_extending() {
    let mut driver = TuiDriver::new(CellGridDemo::new(), 100, 20);
    press_with(&mut driver, NamedKey::Tab, Modifiers::default());
    press_with(&mut driver, NamedKey::Enter, Modifiers::default());
    let screen = driver.screen();
    assert!(
        screen.contains("Sel B2 (1 cell, sum 321)"),
        "Tab then Enter should walk one column right and one row down, to B2:\n{screen}"
    );
}

#[test]
fn cell_grid_clicking_a_column_letter_selects_that_whole_column() {
    let mut driver = TuiDriver::new(CellGridDemo::new(), 100, 20);
    let before = driver.screen();
    let (x, y) = driver
        .find("Q2 2024")
        .unwrap_or_else(|| panic!("second metric column's header cell not painted:\n{before}"));
    // The column-letter strip is the row above the frozen header row the
    // cell text lands on, so step up one line height from the cell.
    let line_height = driver.backend().line_height();
    driver.click(x, y - line_height);
    let after = driver.screen();
    assert!(
        after.contains("Sel C1:C100000 (100000 cells)"),
        "clicking column C's letter should select all 100,000 of its rows — too many to \
         sum every frame, so no sum is appended:\n{after}"
    );
}

#[test]
fn cell_grid_dragging_across_body_cells_selects_a_rectangle() {
    let mut driver = TuiDriver::new(CellGridDemo::new(), 100, 20);
    let screen = driver.screen();
    let (x0, y0) = driver
        .find("North 1")
        .unwrap_or_else(|| panic!("row 2's region cell not painted:\n{screen}"));
    let (_, y1) = driver
        .find("East 3")
        .unwrap_or_else(|| panic!("row 4's region cell not painted:\n{screen}"));
    let (x1, _) = driver
        .find("Q3 2024")
        .unwrap_or_else(|| panic!("third metric column's header cell not painted:\n{screen}"));
    driver.drag(x0, y0, x1, y1);
    let after = driver.screen();
    assert!(
        after.contains("Sel A2:D4 (12 cells, sum 5778)"),
        "dragging from A2 across to D4 should select that 3x4 rectangle; the frozen region \
         column (A) is text, so the sum covers only the 9 numeric B..D cells:\n{after}"
    );
}

#[test]
fn cell_grid_ctrl_a_selects_the_whole_sheet() {
    let mut driver = TuiDriver::new(CellGridDemo::new(), 100, 20);
    driver.dispatch(UiEvent::KeyPressed {
        key: Key::Char('a'),
        modifiers: ctrl_only(),
        repeat: false,
    });
    let after = driver.screen();
    assert!(
        after.contains("Sel A1:GR100000 (20000000 cells)"),
        "Ctrl+A should select every cell in the 100,000x200 sheet:\n{after}"
    );
}

#[test]
fn cell_grid_frozen_panes_stay_put_while_the_body_scrolls_to_follow_the_cursor() {
    let mut driver = TuiDriver::new(CellGridDemo::new(), 100, 20);
    let before = driver.screen();
    assert!(
        before.contains("North 1"),
        "first body row should be visible before scrolling:\n{before}"
    );

    press_with(&mut driver, NamedKey::End, ctrl_only());

    let after = driver.screen();
    assert_ne!(
        before, after,
        "Ctrl+End should scroll the body to the sheet's last cell"
    );
    assert!(
        after.contains("Sel GR100000 (1 cell, sum 30003879)"),
        "Ctrl+End should put the cursor on the bottom-right cell GR100000, far past any \
         single page, and the status bar's row/column numbers should match it exactly:\n{after}"
    );
    assert!(
        !after.contains("North 1"),
        "the first body row should have scrolled out of view:\n{after}"
    );
    // The frozen row and column are pinned, so the sheet's own corner
    // cell is still painted — and the line it sits on is still the
    // frozen metric-name header, not a scrolled-in body row of figures.
    let header_line = after
        .lines()
        .find(|line| line.contains("Region"))
        .unwrap_or_else(|| panic!("frozen corner cell scrolled away:\n{after}"));
    assert!(
        header_line.contains('Q') && !header_line.contains('$'),
        "the pinned line must still be the frozen header row, not body figures:\n{after}"
    );
    assert!(
        after.contains("Pacifi"),
        "the frozen region column must still paint row labels after scrolling:\n{after}"
    );
}

#[test]
fn cell_grid_pressing_q_exits() {
    let mut driver = TuiDriver::new(CellGridDemo::new(), 100, 20);
    assert!(!driver.exited());
    driver.type_char('q');
    assert!(driver.exited(), "'q' should make the app exit");
}

/// Cell A1's own portion of its row's screen line — everything before
/// the frozen-column divider (`│`). A1 is the frozen corner cell, so the
/// rest of that line is the frozen header row's *other* cells (e.g.
/// `"Q3 2024"`), which would otherwise false-positive a bare digit
/// search like `contains('3')`.
fn cell_a1_line(driver: &TuiDriver<CellGridDemo>, y: f32) -> String {
    driver
        .screen()
        .lines()
        .nth(y as usize)
        .and_then(|line| line.split('│').next())
        .unwrap_or_default()
        .to_string()
}

#[test]
fn cell_grid_typing_a_formula_and_pressing_enter_commits_the_engines_evaluated_value() {
    let mut driver = TuiDriver::new(CellGridDemo::new(), 100, 20);
    // "Region" also starts out mirrored in the formula bar (it's A1's
    // own raw text), so anchor on "Q1 2024" instead — unique to the
    // frozen header row A1 sits on — to get that row's screen `y`.
    let (_, y) = driver
        .find("Q1 2024")
        .expect("the frozen header row starts out showing its metric names");

    for ch in "=1+2".chars() {
        driver.type_char(ch);
    }
    let editing = driver.screen();
    assert!(
        editing.contains("=1+2"),
        "the inline editor should paint the in-progress formula text:\n{editing}"
    );

    press_with(&mut driver, NamedKey::Enter, Modifiers::default());
    let after = driver.screen();
    assert!(
        !after.contains("=1+2"),
        "the raw formula text must not still be painted once committed:\n{after}"
    );
    let a1_line = cell_a1_line(&driver, y);
    assert!(
        !a1_line.contains("Region") && a1_line.contains('3'),
        "the app's own evaluator should replace A1's placeholder \"Region\" with its evaluated result \"3\":\n{a1_line:?}\nfull screen:\n{after}"
    );
    assert!(
        after.contains("Sel A2 (1 cell)"),
        "Enter should commit and move the cursor down to A2, as in Excel:\n{after}"
    );
}

#[test]
fn cell_grid_escape_cancels_the_edit_and_leaves_the_original_cell_text() {
    let mut driver = TuiDriver::new(CellGridDemo::new(), 100, 20);
    let before = driver.screen();
    driver.type_char('x');
    assert!(
        driver.screen_contains("x"),
        "typing should open the inline editor:\n{}",
        driver.screen()
    );

    press_with(&mut driver, NamedKey::Escape, Modifiers::default());
    let after = driver.screen();
    assert_eq!(
        before, after,
        "Escape should cancel the edit and restore the cell's original text"
    );
    assert!(
        !driver.exited(),
        "Escape should cancel the in-progress edit, not quit the app"
    );
}

#[test]
fn cell_grid_f2_seeds_the_editor_with_the_cells_existing_text_not_empty() {
    let mut driver = TuiDriver::new(CellGridDemo::new(), 100, 20);
    // The cursor starts on A1 ("Region"), the frozen corner cell. F2
    // seeds the editor with that existing text and places the cursor at
    // its end — appending '!' should read "Region!", not just "!" (a
    // plain keypress's "typing replaces" behaviour).
    press_with(&mut driver, NamedKey::F(2), Modifiers::default());
    driver.type_char('!');
    assert!(
        driver.screen_contains("Region!"),
        "F2 should seed the editor with the cell's existing text and place the cursor at its end, not start it empty:\n{}",
        driver.screen()
    );
}

/// F2 opens the edit in `CellEditMode::Edit`, where Left moves the caret
/// inside the buffer instead of committing — so two Lefts then a
/// character land that character mid-text and the grid cursor never
/// leaves A1.
#[test]
fn cell_grid_f2_edit_mode_left_arrow_moves_the_caret_inside_the_text() {
    let mut driver = TuiDriver::new(CellGridDemo::new(), 100, 20);
    press_with(&mut driver, NamedKey::F(2), Modifiers::default());
    assert!(
        driver.screen_contains("Mode Edit"),
        "F2 starts the edit in Edit mode:\n{}",
        driver.screen()
    );

    press_with(&mut driver, NamedKey::Left, Modifiers::default());
    press_with(&mut driver, NamedKey::Left, Modifiers::default());
    driver.type_char('-');
    let after = driver.screen();
    assert!(
        after.contains("Regi-on"),
        "two Lefts should move the caret back two characters, not commit:\n{after}"
    );
    assert!(
        after.contains("Sel A1 (1 cell)"),
        "the grid cursor stays on the edited cell:\n{after}"
    );
}

/// Typing over a cell opens the edit in the default
/// `CellEditMode::Enter`, where Left still commits and moves the grid
/// cursor one column left.
#[test]
fn cell_grid_typing_starts_enter_mode_where_left_commits_and_moves() {
    let mut driver = TuiDriver::new(CellGridDemo::new(), 100, 20);
    press_with(&mut driver, NamedKey::Right, Modifiers::default());
    driver.type_char('5');
    assert!(
        driver.screen_contains("Mode Enter"),
        "typing starts the edit in Enter mode:\n{}",
        driver.screen()
    );

    press_with(&mut driver, NamedKey::Left, Modifiers::default());
    let after = driver.screen();
    assert!(
        after.contains("Sel A1 (1 cell)"),
        "Left should commit the edit and move the cursor one column left:\n{after}"
    );
    assert!(after.contains("Mode ready"), "the edit is over:\n{after}");
}

/// F2 pressed during an edit bubbles out of `CellGrid::handle` to the
/// demo, which toggles the mode with it.
#[test]
fn cell_grid_f2_during_an_edit_toggles_the_keyboard_mode() {
    let mut driver = TuiDriver::new(CellGridDemo::new(), 100, 20);
    driver.type_char('7');
    assert!(driver.screen_contains("Mode Enter"), "{}", driver.screen());

    press_with(&mut driver, NamedKey::F(2), Modifiers::default());
    assert!(
        driver.screen_contains("Mode Edit"),
        "F2 during an edit switches to Edit mode:\n{}",
        driver.screen()
    );

    press_with(&mut driver, NamedKey::F(2), Modifiers::default());
    assert!(
        driver.screen_contains("Mode Enter"),
        "and back again:\n{}",
        driver.screen()
    );
}

#[test]
fn cell_grid_tab_commits_and_moves_right_while_editing() {
    let mut driver = TuiDriver::new(CellGridDemo::new(), 100, 20);
    driver.type_char('5');
    press_with(&mut driver, NamedKey::Tab, Modifiers::default());
    let after = driver.screen();
    assert!(
        after.contains("Sel B1 (1 cell)"),
        "Tab should commit the edit and move the cursor one column right:\n{after}"
    );
}

#[test]
fn cell_grid_editing_through_the_formula_bar_updates_the_cell() {
    let mut driver = TuiDriver::new(CellGridDemo::new(), 100, 20);
    // The formula bar starts out mirroring A1's own raw text — it's the
    // *first* "Region" painted on screen (it sits above the grid), so
    // this is the formula bar's own position, not the cell's.
    let (x, y) = driver
        .find("Region")
        .expect("the formula bar mirrors the cursor cell's raw text at startup");
    driver.click(x, y);

    // Clicking the formula bar opens the edit the same way F2 does —
    // seeded with the cell's existing text, cursor at its end — so
    // select-all-then-type replaces it, the same as any text field.
    driver.dispatch(UiEvent::KeyPressed {
        key: Key::Char('a'),
        modifiers: ctrl_only(),
        repeat: false,
    });
    for ch in "hello".chars() {
        driver.type_char(ch);
    }
    let editing = driver.screen();
    assert!(
        editing.contains("[hello"),
        "typing after Ctrl+A in the formula bar should replace A1's old text in its own \
         bracketed text field:\n{editing}"
    );

    press_with(&mut driver, NamedKey::Enter, Modifiers::default());
    let after = driver.screen();
    let (_, header_y) = driver
        .find("Q1 2024")
        .expect("the frozen header row is still painted after the edit commits");
    let a1_line = cell_a1_line(&driver, header_y);
    assert!(
        a1_line.contains("hello") && !a1_line.contains("Region"),
        "committing from the formula bar should write through to A1 the same way \
         committing from the grid's own inline editor does:\n{a1_line:?}\nfull screen:\n{after}"
    );
}

#[test]
fn cell_grid_page_down_scrolls_far_into_the_sheet_with_contiguous_row_numbers() {
    let mut driver = TuiDriver::new(CellGridDemo::new(), 100, 20);
    for _ in 0..20 {
        press_with(&mut driver, NamedKey::PageDown, Modifiers::default());
    }
    let after = driver.screen();

    // Each painted row's own number, read straight off the frozen
    // gutter (the digits immediately before the frozen region-name
    // cell's divider, e.g. the "47" in "47East 3 │"). The exact
    // regression class a windowing bug produces is a gap or a repeat
    // in this sequence, not a wrong absolute offset — so assert
    // contiguity rather than hardcoding the page size's arithmetic.
    let row_numbers: Vec<usize> = after
        .lines()
        .filter_map(|line| line.split('│').next())
        .filter_map(|gutter| {
            let digits: String = gutter
                .trim_start()
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            digits.parse::<usize>().ok()
        })
        .collect();

    let mut iter = row_numbers.iter().copied();
    assert_eq!(
        iter.next(),
        Some(1),
        "the frozen header row's own number should still read 1 after scrolling the body:\n{after}\nrow numbers seen: {row_numbers:?}"
    );
    let body: Vec<usize> = iter.collect();
    assert!(
        body.len() >= 2,
        "expected several body rows after paging deep into the sheet:\n{after}"
    );
    assert!(
        body[0] > 1,
        "20 Page Downs should have scrolled well past row 1:\n{after}\nrow numbers seen: {row_numbers:?}"
    );
    for pair in body.windows(2) {
        assert_eq!(
            pair[1],
            pair[0] + 1,
            "the gutter's row numbers should be contiguous after a deep scroll, with no \
             gap or repeat — the exact symptom a windowed-cells-vs-scroll-offset bug \
             produces:\n{after}\nrow numbers seen: {row_numbers:?}"
        );
    }
}

#[test]
fn cell_grid_tabs_switch_between_independent_sheets() {
    let mut driver = TuiDriver::new(CellGridDemo::new(), 100, 20);

    // Edit A1 on the first ("Sales") sheet.
    driver.type_char('x');
    press_with(&mut driver, NamedKey::Enter, Modifiers::default());
    let sales_edited = driver.screen();
    assert!(
        !sales_edited.contains("Region"),
        "A1 on the Sales sheet should show the committed edit, not its placeholder:\n{sales_edited}"
    );

    // Switch to the second ("Inventory") tab — its own A1 is untouched.
    let (ix, iy) = driver
        .find(" Inventory ")
        .expect("the Inventory tab should be painted in the tab bar");
    driver.click(ix, iy);
    let inventory = driver.screen();
    assert!(
        inventory.contains("Region"),
        "switching tabs should show the Inventory sheet's own untouched A1, not the \
         Sales sheet's edit:\n{inventory}"
    );

    // Switch back — the Sales sheet's edit is still there, independent
    // per-sheet state, not clobbered by visiting another tab.
    let (sx, sy) = driver
        .find(" Sales ")
        .expect("the Sales tab should still be painted in the tab bar");
    driver.click(sx, sy);
    let sales_again = driver.screen();
    assert!(
        !sales_again.contains("Region"),
        "switching back to Sales should restore its own edit, not reset to the placeholder:\n{sales_again}"
    );
}

/// The style of the cell where `row`'s label starts, in
/// `tui_commands_demo`'s list — the paint-level signal for "this row is
/// the selected one", found by text so no coordinate is hardcoded.
#[cfg(feature = "control")]
fn commands_demo_row_style(
    driver: &TuiDriver<tui_commands_demo_ex::CommandsDemo>,
    row: &str,
) -> quadraui::tui::testing::CellStyle {
    let (x, y) = driver
        .find(row)
        .unwrap_or_else(|| panic!("row {row:?} should be painted:\n{}", driver.screen()));
    driver
        .style_at(x as u16, y as u16)
        .unwrap_or_else(|| panic!("row {row:?}'s first cell should be on screen"))
}

/// `tui_commands_demo`'s "Level 2" commands act on the same model the
/// keyboard does: `count` reports the real row count, `select` moves the
/// painted selection highlight (the same visible effect `Down` has), and
/// an out-of-range index is a clean error, not a silent clamp. These are
/// the exact `command_specs`/`run_command` calls `quadraui-mcp`'s
/// `tools/list`/`tools/call` and `control::cli::run` both route to.
#[cfg(feature = "control")]
#[test]
fn tui_commands_demo_level_2_commands_move_the_painted_selection() {
    use quadraui::AppLogic;
    use tui_commands_demo_ex::CommandsDemo;

    let mut driver = TuiDriver::new(CommandsDemo::new(), 60, 14);

    let names: Vec<String> = driver
        .app()
        .command_specs()
        .into_iter()
        .map(|spec| spec.name)
        .collect();
    assert_eq!(
        names,
        vec!["select".to_string(), "count".to_string()],
        "the demo should advertise both Level 2 commands, in registration order"
    );

    let screen = driver.screen();
    assert!(
        screen.contains("alpha") && screen.contains("delta"),
        "every row should be painted:\n{screen}"
    );

    // Row 0 starts selected, so its cells paint differently from a
    // resting row's — that difference is what the assertions below
    // track as the selection moves.
    let selected_at_start = commands_demo_row_style(&driver, "alpha");
    let resting_at_start = commands_demo_row_style(&driver, "delta");
    assert_ne!(
        selected_at_start,
        resting_at_start,
        "the selected row should paint distinctly from a resting row:\n{}",
        driver.screen()
    );

    // `count` only reads the model, and answers the real row count.
    assert_eq!(
        driver
            .app_mut()
            .run_command("count", serde_json::json!({}))
            .expect("count should succeed"),
        serde_json::json!({"count": 4}),
    );

    // `select` mutates it, and the next frame shows the move.
    assert_eq!(
        driver
            .app_mut()
            .run_command("select", serde_json::json!({"index": 3}))
            .expect("select should succeed"),
        serde_json::json!({"selected": 3}),
    );
    driver.render();
    assert_eq!(
        commands_demo_row_style(&driver, "delta"),
        selected_at_start,
        "after select(3) the last row should carry the selection paint:\n{}",
        driver.screen()
    );
    assert_eq!(
        commands_demo_row_style(&driver, "alpha"),
        resting_at_start,
        "after select(3) the first row should go back to resting paint:\n{}",
        driver.screen()
    );

    // An out-of-range index is refused, and leaves the painted
    // selection where it was.
    let err = driver
        .app_mut()
        .run_command("select", serde_json::json!({"index": 99}))
        .expect_err("select(99) should fail on a four-row list");
    assert!(
        err.to_string().contains("99"),
        "the error should name the offending index, got {err}"
    );
    driver.render();
    assert_eq!(
        commands_demo_row_style(&driver, "delta"),
        selected_at_start,
        "a refused select must not move the selection:\n{}",
        driver.screen()
    );
}

/// The interactive path and the `--json` CLI path reach the same model:
/// `Up`/`Down` move the painted selection, and
/// `control::cli::run_result` answers the same JSON a command run
/// against the live app does — the claim `tui_commands_demo`'s module
/// doc makes about running "two ways with zero code difference".
#[cfg(feature = "control")]
#[test]
fn tui_commands_demo_keyboard_and_json_cli_reach_the_same_commands() {
    use quadraui::AppLogic;
    use tui_commands_demo_ex::CommandsDemo;

    let mut driver = TuiDriver::new(CommandsDemo::new(), 60, 14);
    let selected_paint = commands_demo_row_style(&driver, "alpha");

    driver.press_named(NamedKey::Down);
    driver.render();
    assert_eq!(
        commands_demo_row_style(&driver, "beta"),
        selected_paint,
        "Down should move the painted selection to the second row:\n{}",
        driver.screen()
    );

    driver.press_named(NamedKey::Up);
    driver.render();
    assert_eq!(
        commands_demo_row_style(&driver, "alpha"),
        selected_paint,
        "Up should move it back to the first row:\n{}",
        driver.screen()
    );

    // 'q' exits, the same way the module doc advertises.
    driver.press(Key::Char('q'));
    assert!(driver.exited(), "'q' should exit the demo");

    // The `--json` helper runs the same commands against a fresh
    // instance, with no driver, no backend and no event loop.
    let mut cli_app = CommandsDemo::new();
    assert_eq!(
        quadraui::control::cli::run_result(&mut cli_app, &["count".to_string()]),
        Ok(serde_json::json!({"count": 4})),
    );
    assert_eq!(
        quadraui::control::cli::run_result(
            &mut cli_app,
            &["select".to_string(), r#"{"index": 2}"#.to_string()],
        ),
        Ok(serde_json::json!({"selected": 2})),
    );
    assert_eq!(
        cli_app
            .run_command("select", serde_json::json!({"index": 2}))
            .expect("select should succeed against the CLI-driven instance"),
        serde_json::json!({"selected": 2}),
        "the CLI helper and a direct run_command are the same call"
    );
}

/// Black-box acceptance test for `tui_mcp_demo`: a real `quadraui-mcp`
/// client, connected over a Unix-domain socket, drives the headless
/// example through `initialize` → `tools/list` → a Level 2 app command
/// (`filter`) → a Level 1 UI action (`act`, clicking a list row) →
/// `snapshot`, then asserts the *rendered* detail pane changed — not
/// just the model — the same three-thread shape
/// `quadraui-mcp/tests/mcp_tui_roundtrip.rs` uses for its own app, with
/// `TuiDriver::service_control` standing in for a live `TuiRunner`'s own
/// per-iteration call.
#[cfg(all(unix, feature = "control"))]
#[test]
fn tui_mcp_demo_filter_then_act_moves_the_painted_detail_pane() {
    use quadraui::control::channel;
    use quadraui::{A11yNodeId, WidgetId};
    use quadraui_mcp::Transport;
    use serde_json::{json, Value};
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread;
    use std::time::{Duration, Instant};
    use tui_mcp_demo_ex::McpDemo;

    /// One JSON-RPC round trip: writes `request` as a line, reads one
    /// line back, parses it as JSON.
    fn call(stream: &mut UnixStream, reader: &mut BufReader<UnixStream>, request: &Value) -> Value {
        let mut line = serde_json::to_string(request).expect("request serializes");
        line.push('\n');
        stream.write_all(line.as_bytes()).expect("write request");
        stream.flush().expect("flush request");

        let mut response_line = String::new();
        reader.read_line(&mut response_line).expect("read response");
        assert!(
            !response_line.is_empty(),
            "server closed the connection before answering {request}"
        );
        serde_json::from_str(&response_line)
            .unwrap_or_else(|e| panic!("response {response_line:?} is not valid JSON: {e}"))
    }

    /// Finds the node with id `target` anywhere under `node` (a
    /// snapshot's `"root"` value, or one of its `"children"`).
    fn find_node(node: &Value, target: u64) -> Option<Value> {
        if node.get("id").and_then(Value::as_u64) == Some(target) {
            return Some(node.clone());
        }
        node.get("children")?
            .as_array()?
            .iter()
            .find_map(|child| find_node(child, target))
    }

    // `TuiDriver::new` calls `McpDemo::setup` exactly like a live
    // `TuiRunner` does, so this exercises the example's own
    // frame-capture wiring rather than the test turning it on itself:
    // if the example ever stopped enabling capture, `snapshot`/`act`
    // below would fail with the same error a real agent would see.
    let mut driver = TuiDriver::new(McpDemo::new(), 80, 20);
    {
        let (backend, _app) = driver.parts_mut();
        assert!(
            backend.last_frame().is_some(),
            "McpDemo::setup should have enabled frame capture already"
        );
    }
    driver.render();

    let before_screen = driver.screen();
    assert!(
        before_screen.contains("crisp, sweet fruit"),
        "apple should start selected, with its detail painted:\n{before_screen}"
    );

    let waker = driver.backend().waker();
    let (handle, port) = channel(waker);

    // Short, deliberately: a Unix socket path is capped at `SUN_LEN`
    // (~104 bytes including the null terminator on macOS/BSD), and
    // `std::env::temp_dir()` alone can already use half of that budget —
    // unlike a plain tempfile, there is no library-level fallback if the
    // joined path doesn't fit.
    let socket_path = std::env::temp_dir().join(format!("qd-mcp-demo-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&socket_path);

    let server_socket_path = socket_path.clone();
    let server =
        thread::spawn(move || quadraui_mcp::serve(handle, Transport::Unix(server_socket_path)));

    // `TuiDriver` isn't `Send`, so it stays on this thread, which plays
    // the runner's role (servicing the control port in a loop) while a
    // background thread plays the MCP client.
    let client_done = Arc::new(AtomicBool::new(false));
    let worker_done = client_done.clone();
    let socket_path_for_client = socket_path.clone();
    let client = thread::spawn(move || {
        // Dial the server's socket, retrying past both halves of its
        // startup: the file not existing yet, and `bind()` creating the
        // path a syscall before `listen()` puts it in a state that
        // accepts connections — a connect in that gap fails with
        // `ConnectionRefused` even though the path is already present.
        // Retrying the connect itself (not just polling for the path)
        // covers both.
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut stream = loop {
            match UnixStream::connect(&socket_path_for_client) {
                Ok(stream) => break stream,
                Err(e) => {
                    assert!(
                        Instant::now() < deadline,
                        "never connected to the MCP socket: {e}"
                    );
                    thread::sleep(Duration::from_millis(1));
                }
            }
        };
        let mut reader = BufReader::new(stream.try_clone().expect("clone the connected stream"));

        let init = call(
            &mut stream,
            &mut reader,
            &json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {"protocolVersion": "2024-11-05"},
            }),
        );
        assert_eq!(init["result"]["serverInfo"]["name"], json!("quadraui-mcp"));

        let listed = call(
            &mut stream,
            &mut reader,
            &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        );
        let tool_names: Vec<&str> = listed["result"]["tools"]
            .as_array()
            .expect("tools array")
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            tool_names,
            vec![
                "snapshot",
                "act",
                "key",
                "type",
                "screenshot",
                "filter",
                "clear_filter"
            ],
            "the five built-ins plus both Level 2 app commands, in that order"
        );

        // Level 2: narrow the list down with the app-defined `filter`
        // command. "a" matches apple, banana and date, in catalogue
        // order — `filter` resets the selection to the first match
        // (apple), so a later `act` on a *different* row is what
        // actually moves the painted selection.
        let filtered = call(
            &mut stream,
            &mut reader,
            &json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {"name": "filter", "arguments": {"query": "a"}},
            }),
        );
        assert_eq!(
            filtered["result"]["isError"],
            json!(false),
            "filter call failed: {filtered:?}"
        );
        let filtered_text: Value =
            serde_json::from_str(filtered["result"]["content"][0]["text"].as_str().unwrap())
                .expect("filter's result is JSON");
        assert_eq!(filtered_text, json!({"matches": 3}));

        // Level 1: select the third filtered row ("date") through the
        // same UI-level `act` tool any app gets for free.
        let row_2_id = A11yNodeId::for_widget(&WidgetId::new("items"))
            .child("item.2")
            .as_u64();
        let acted = call(
            &mut stream,
            &mut reader,
            &json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": {"name": "act", "arguments": {"node": row_2_id, "action": "click"}},
            }),
        );
        assert_eq!(
            acted["result"]["isError"],
            json!(false),
            "act call failed: {acted:?}"
        );

        // The control channel dispatches synchronously, but the
        // accessibility tree snapshot comes from the most recently
        // *painted* frame — poll `snapshot` until the runner thread's
        // next repaint picks the selection change up.
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let after = call(
                &mut stream,
                &mut reader,
                &json!({
                    "jsonrpc": "2.0",
                    "id": 5,
                    "method": "tools/call",
                    "params": {"name": "snapshot", "arguments": {}},
                }),
            );
            let tree: Value =
                serde_json::from_str(after["result"]["content"][0]["text"].as_str().unwrap())
                    .expect("snapshot content is a JSON tree");
            let row = find_node(&tree["root"], row_2_id).expect("row 2 present after filtering");
            if row["selected"] == json!(true) {
                break;
            }
            assert!(Instant::now() < deadline, "selection never became visible");
            thread::sleep(Duration::from_millis(1));
        }

        worker_done.store(true, Ordering::SeqCst);
    });

    let deadline = Instant::now() + Duration::from_secs(10);
    while !client_done.load(Ordering::SeqCst) {
        driver.service_control(&port);
        assert!(Instant::now() < deadline, "MCP client never finished");
        thread::sleep(Duration::from_millis(1));
    }
    client.join().expect("client thread panicked");

    // Assert on the *rendered* screen, per the acceptance bar: the
    // detail pane painted "date"'s description, not apple's.
    driver.render();
    let after_screen = driver.screen();
    assert!(
        after_screen.contains("dries well for snacking"),
        "act should have moved the painted detail pane to date's description:\n{after_screen}"
    );
    assert!(
        !after_screen.contains("crisp, sweet fruit"),
        "the stale apple detail text must not still be painted:\n{after_screen}"
    );

    let _ = std::fs::remove_file(&socket_path);
    // `server` is an infinite accept loop with no shutdown signal — its
    // thread leaks for the rest of the test process, which exits with
    // this test binary; nothing to join.
    drop(server);
}

// ── `TabBar`'s chrome / icon / glyph descriptor fields ───────────────
//
// `draw_primitive(rect, &bar)` paints a chrome, icon or glyph-override
// tab strip from the descriptor's own `chrome`/`icons`/`glyphs` fields —
// the only route a tab strip paints by. These tests pin each field's
// visible effect on the painted row and on the per-tab hit ranges the
// seam resolves.
mod tab_bar_descriptor_fields {
    use quadraui::tui::testing::{CellStyle, TuiDriver};
    use quadraui::{
        AppLogic, Backend, Color, DrawsPrimitives, Reaction, Rect, TabBar, TabBarGlyphs,
        TabBarLayout, TabChrome, TabFrame, TabIcon, TabItem, UiEvent, WidgetId,
    };
    use std::cell::RefCell;

    /// Wide enough for three tabs, their close glyphs, bracket framing
    /// and an icon column, so no case clips.
    const BAR: Rect = Rect::new(0.0, 0.0, 44.0, 1.0);

    const LABELS: [&str; 3] = ["main.rs", "lib.rs", "mod.rs"];

    /// The tab list every case shares: tab 1 active, all closable, so
    /// the close glyph, the active-tab treatment and the bracket frame
    /// all have something to land on.
    fn tabs() -> Vec<TabItem> {
        LABELS
            .iter()
            .enumerate()
            .map(|(i, label)| TabItem {
                label: (*label).to_string(),
                is_active: i == 1,
                is_closable: true,
                ..Default::default()
            })
            .collect()
    }

    /// One chrome/icon/glyph configuration, carried on the descriptor
    /// by [`Self::descriptor`].
    #[derive(Clone, Copy, Debug)]
    enum Case {
        /// No frame, no focus ring, no icons, default glyphs.
        DefaultChrome,
        /// Bracket framing around the active tab plus a focus-visible
        /// tab index.
        FocusedFrame,
        /// A per-tab icon on every tab.
        Icons,
        /// `TabBarGlyphs::new().with_close_glyph("X")`.
        CloseGlyph,
    }

    impl Case {
        fn chrome(self) -> TabChrome {
            match self {
                Case::FocusedFrame => {
                    TabChrome::new(TabFrame::Brackets).with_focused_index(Some(1))
                }
                _ => TabChrome::default(),
            }
        }

        fn icons(self) -> Vec<Option<TabIcon>> {
            match self {
                Case::Icons => vec![
                    Some(TabIcon {
                        glyph: "R".to_string(),
                        color: Color::rgb(222, 165, 132),
                    }),
                    None,
                    Some(TabIcon {
                        glyph: "M".to_string(),
                        color: Color::rgb(120, 170, 240),
                    }),
                ],
                _ => Vec::new(),
            }
        }

        fn glyphs(self) -> TabBarGlyphs {
            match self {
                Case::CloseGlyph => TabBarGlyphs::new().with_close_glyph("X"),
                _ => TabBarGlyphs::new(),
            }
        }

        /// The descriptor the seam paints: chrome, icons and glyphs all
        /// carried as fields.
        fn descriptor(self) -> TabBar {
            TabBar {
                id: WidgetId::new("tabs:parity"),
                tabs: tabs(),
                chrome: self.chrome(),
                icons: self.icons(),
                glyphs: self.glyphs(),
                ..Default::default()
            }
        }
    }

    /// `[(start, end)]` per tab index, in the bar's own coordinate
    /// space, with a zero-width sentinel for a tab the layout clipped —
    /// the same convention `Backend`'s own hit reporting uses.
    fn tab_ranges(layout: &TabBarLayout, tab_count: usize) -> Vec<(f32, f32)> {
        let mut ranges = vec![(0.0, 0.0); tab_count];
        for vt in &layout.visible_tabs {
            ranges[vt.tab_idx] = (vt.bounds.x, vt.bounds.x + vt.bounds.width);
        }
        ranges
    }

    /// Paints one strip through the widget seam and records the per-tab
    /// hit ranges it resolved.
    struct SeamApp {
        case: Case,
        ranges: RefCell<Vec<(f32, f32)>>,
    }

    impl AppLogic for SeamApp {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let layout = backend.draw_primitive(BAR, &self.case.descriptor()).layout;
            *self.ranges.borrow_mut() = tab_ranges(&layout, LABELS.len());
        }

        fn handle(&mut self, _event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
            Reaction::Continue
        }
    }

    /// The painted bar row, its text, and the hit ranges the seam
    /// resolved for `case`.
    fn paint(case: Case) -> (Vec<(char, CellStyle)>, String, Vec<(f32, f32)>) {
        let mut driver = TuiDriver::new(
            SeamApp {
                case,
                ranges: RefCell::new(Vec::new()),
            },
            BAR.width as u16,
            2,
        );
        driver.render();
        let row = driver.styled_row(0);
        let text: String = row.iter().map(|(ch, _)| *ch).collect();
        let ranges = driver.app().ranges.borrow().clone();
        (row, text, ranges)
    }

    /// The baseline every case shares: the seam painted the labels and
    /// resolved a non-empty hit range for every tab, so a per-field
    /// assertion below can't pass vacuously over an unpainted strip.
    fn assert_strip_painted(case: Case) {
        let (row, text, ranges) = paint(case);
        assert!(
            !row.is_empty(),
            "{case:?}: the seam should have painted the bar row"
        );
        for label in LABELS {
            assert!(
                text.contains(label),
                "{case:?}: tab label {label:?} should reach the painted row: {text:?}"
            );
        }
        assert!(
            ranges.iter().all(|(lo, hi)| hi > lo),
            "{case:?}: every tab should have a non-empty hit range: {ranges:?}"
        );
    }

    #[test]
    fn default_chrome_paints_every_label_through_the_seam() {
        assert_strip_painted(Case::DefaultChrome);
        let (_, text, _) = paint(Case::DefaultChrome);
        assert!(
            !text.contains('['),
            "default chrome draws no bracket frame: {text:?}"
        );
    }

    #[test]
    fn focused_frame_chrome_brackets_the_active_tab_through_the_seam() {
        assert_strip_painted(Case::FocusedFrame);
        let (_, text, _) = paint(Case::FocusedFrame);
        assert!(
            text.contains('[') && text.contains(']'),
            "bracket framing should reach the painted row: {text:?}"
        );
    }

    #[test]
    fn icon_descriptor_field_paints_and_widens_its_own_tab_through_the_seam() {
        assert_strip_painted(Case::Icons);
        let (_, with_icons, icon_ranges) = paint(Case::Icons);
        let (_, without, plain_ranges) = paint(Case::DefaultChrome);
        assert!(
            with_icons.contains('R') && with_icons.contains('M'),
            "the descriptor's icon glyphs should reach the painted row: {with_icons:?}"
        );
        assert!(
            !without.contains('R'),
            "an iconless bar must not paint an icon glyph: {without:?}"
        );
        // The icon column has to be reserved by `Primitive::layout`, not
        // just painted over the label: tab 0 carries an icon and so is
        // wider than the same tab without one.
        let width = |r: (f32, f32)| r.1 - r.0;
        assert!(
            width(icon_ranges[0]) > width(plain_ranges[0]),
            "an icon should widen its own tab: {icon_ranges:?} vs {plain_ranges:?}"
        );
    }

    #[test]
    fn close_glyph_descriptor_field_overrides_the_default_through_the_seam() {
        assert_strip_painted(Case::CloseGlyph);
        let (_, overridden, _) = paint(Case::CloseGlyph);
        let (_, default_glyphs, _) = paint(Case::DefaultChrome);
        assert!(
            overridden.contains('X'),
            "the overridden close glyph should reach the painted row: {overridden:?}"
        );
        assert!(
            !default_glyphs.contains('X'),
            "the default close glyph is not the override: {default_glyphs:?}"
        );
    }
}

// ─── RibbonDemo: tab click swaps the painted toolbar row ───────────────────
//
// `Ribbon::layout` stacks the tab strip over the active tab's toolbar with
// `stack_rects`, and `Ribbon::paint`/`paint_cells` paint each child through
// its own primitive painter. These tests drive the real
// `event -> handle -> render` path: a tab click must swap which toolbar's
// buttons are on screen, and a button click on the now-active toolbar must
// reach the app as `UiEvent::Toolbar` — a ribbon that painted both
// toolbars at once, or routed a click to the wrong row, would leave stale
// buttons on screen or silently no-op here.

fn ribbon_demo_bar_id() -> quadraui::WidgetId {
    quadraui::WidgetId::new(ribbon_demo::RIBBON_ID)
}

#[test]
fn ribbon_demo_starts_on_home_with_its_own_toolbar_painted() {
    let driver = TuiDriver::new(RibbonDemo::new(), 100, 10);
    let screen = driver.screen();
    assert!(
        screen.contains("Home"),
        "the Home tab must paint:\n{screen}"
    );
    assert!(
        screen.contains("New") && screen.contains("Save") && screen.contains("Bold"),
        "Home's own toolbar buttons must paint:\n{screen}"
    );
    assert!(
        !screen.contains("Image"),
        "Insert's toolbar must not paint while Home is active:\n{screen}"
    );
}

#[test]
fn ribbon_demo_clicking_a_tab_swaps_the_painted_toolbar() {
    let mut driver = TuiDriver::new(RibbonDemo::new(), 100, 10);
    let bar = ribbon_demo_bar_id();
    let (x, y) = driver
        .tab_center(&bar, 1)
        .expect("the Insert tab should have painted geometry");
    driver.click(x, y);

    let screen = driver.screen();
    assert!(
        screen.contains("Switched to Insert"),
        "the status line must report the new active tab:\n{screen}"
    );
    assert!(
        screen.contains("Image") && screen.contains("Table") && screen.contains("Link"),
        "Insert's own toolbar buttons must now paint:\n{screen}"
    );
    assert!(
        !screen.contains("Save"),
        "Home's toolbar must no longer paint once Insert is active:\n{screen}"
    );
}

#[test]
fn ribbon_demo_clicking_a_toolbar_button_on_the_active_tab_dispatches_it() {
    let mut driver = TuiDriver::new(RibbonDemo::new(), 100, 10);
    let bar = ribbon_demo_bar_id();
    let (x, y) = driver
        .tab_center(&bar, 1)
        .expect("the Insert tab should have painted geometry");
    driver.click(x, y);

    let (x, y) = driver
        .find("Image")
        .unwrap_or_else(|| panic!("Image button not painted:\n{}", driver.screen()));
    driver.click(x, y);

    let screen = driver.screen();
    assert!(
        screen.contains("Ran: ribbon-demo:insert:image"),
        "clicking the active toolbar's button must dispatch its own id:\n{screen}"
    );
}

#[test]
fn ribbon_demo_q_exits() {
    let mut driver = TuiDriver::new(RibbonDemo::new(), 100, 10);
    driver.type_char('q');
    assert!(driver.exited(), "'q' should exit the ribbon demo");
}

// ─── ContainerChromeDemo: `Container::chrome` variants (`tui_container_chrome`) ─

/// Every chrome tile paints its children, the `Group` caption lands on
/// the tile's border, `s` repaints the `Frame` tile with the selection
/// background, and `q` exits.
#[test]
fn tui_container_chrome_paints_each_variant_and_toggles_selection() {
    let mut d = TuiDriver::new(container_chrome_ex::ContainerChromeDemo::new(), 80, 12);
    d.render();
    for label in [
        "None",
        "Fill",
        "Frame",
        "Settings",
        "no chrome",
        "flat fill",
        "bordered",
    ] {
        assert!(d.screen_contains(label), "{label} missing:\n{}", d.screen());
    }
    let (_, caption_y) = d.find("Settings").expect("group caption painted");
    let (_, body_y) = d.find("captioned").expect("group body painted");
    assert!(
        caption_y < body_y,
        "the Group caption sits on the border above its body:\n{}",
        d.screen()
    );

    // The Frame tile's chrome — its fill and border around the
    // children — sampled over a band around the tile's caption.
    let (fx, fy) = d.find("Frame").expect("frame caption painted");
    let (fx, fy) = (fx as u16, fy as u16);
    let tile_styles = |d: &TuiDriver<container_chrome_ex::ContainerChromeDemo>| {
        let mut styles = Vec::new();
        for y in fy.saturating_sub(2)..=fy + 3 {
            for x in fx.saturating_sub(2)..fx + 10 {
                styles.push(d.style_at(x, y).map(|s| (s.fg, s.bg)));
            }
        }
        styles
    };
    let before = tile_styles(&d);
    d.type_char('s');
    d.render();
    assert_ne!(
        before,
        tile_styles(&d),
        "selecting the Frame tile repaints its chrome in the selection colours"
    );

    d.type_char('q');
    assert!(d.exited(), "'q' should exit the chrome demo");
}

// ─── Gallery: clickable app-layer containers (`tui_container_click`) ──────

/// A click on a tile's caption selects the whole tile, a double click opens
/// it, and the star button inside a tile keeps its own click.
#[test]
fn tui_container_click_tiles_answer_clicks_as_a_whole() {
    let mut d = TuiDriver::new(
        quadraui::app::Run::new(container_click_ex::Gallery::new()),
        60,
        10,
    );
    d.render();
    let (x, y) = d.find("photo.png").expect("caption on screen");
    d.click(x, y);
    d.render();
    assert!(d.screen_contains("Selected: photo.png"), "{}", d.screen());
    d.double_click(x, y);
    d.render();
    assert!(d.screen_contains("Opened: photo.png"), "{}", d.screen());
    assert_eq!(d.app().starred, [false; container_click_ex::FILES.len()]);
}

// ─── EditorDemo: the app-layer EditorWidget over a vim/VS Code session ─────

fn editor_driver() -> TuiDriver<quadraui::app::Run<editor_widget_ex::EditorDemo>> {
    TuiDriver::new(
        quadraui::app::Run::new(editor_widget_ex::EditorDemo::new()),
        60,
        12,
    )
}

/// Clicks the editor's first line, just right of its text, giving it
/// keyboard focus.
fn focus_editor(driver: &mut TuiDriver<quadraui::app::Run<editor_widget_ex::EditorDemo>>) {
    let (x, y) = driver.find("fn main").expect("editor text painted");
    driver.click(x, y);
}

#[test]
fn editor_widget_paints_the_document_with_line_numbers_and_status() {
    let driver = editor_driver();
    let screen = driver.screen();
    assert!(driver.screen_contains("fn main() {"), "{screen}");
    assert!(driver.screen_contains("let greeting"), "{screen}");
    // `fn main() { … }` is itself an indent-derived fold, open, so its
    // gutter's spare column carries that marker instead of a blank.
    assert!(driver.screen_contains("1-fn main"), "gutter:\n{screen}");
    assert!(driver.screen_contains("[vim]"), "status:\n{screen}");
    // The keyword highlighter styled `fn` bold, unlike plain `main`.
    let fn_cell = driver.find_bounds("fn main").expect("first line");
    let fn_style = driver
        .style_at(fn_cell.x as u16, fn_cell.y as u16)
        .expect("styled cell");
    let main_style = driver
        .style_at(fn_cell.x as u16 + 3, fn_cell.y as u16)
        .expect("styled cell");
    assert_ne!(fn_style.fg, main_style.fg, "keyword span coloured");
}

#[test]
fn editor_widget_types_in_vim_insert_mode_and_undoes() {
    let mut driver = editor_driver();
    focus_editor(&mut driver);
    driver.type_char('i');
    assert!(
        driver.screen_contains("-- Insert --"),
        "{}",
        driver.screen()
    );
    for c in "abc".chars() {
        driver.type_char(c);
    }
    assert!(driver.app().editor.text().contains("abc"));
    assert!(driver.screen_contains("abc"), "{}", driver.screen());
    driver.press_named(NamedKey::Escape);
    assert!(!driver.exited(), "Escape leaves Insert mode, not the app");
    assert!(
        driver.screen_contains("-- Normal --"),
        "{}",
        driver.screen()
    );
    driver.type_char('u');
    assert_eq!(driver.app().editor.text(), editor_widget_ex::SAMPLE);
    assert!(!driver.screen_contains("abc"), "{}", driver.screen());
}

#[test]
fn editor_widget_f3_wraps_a_long_line_onto_the_row_below() {
    let mut driver = editor_driver();
    focus_editor(&mut driver);
    driver.type_char('o');
    let long = "x".repeat(80);
    for c in long.chars() {
        driver.type_char(c);
    }
    driver.press_named(NamedKey::Escape);
    assert!(
        !driver.screen_contains(&long),
        "unwrapped, the 80-char line should run off the 60-col viewport:\n{}",
        driver.screen()
    );

    driver.press_named(NamedKey::F(3));
    let wrapped = driver.screen();
    assert!(wrapped.contains("[wrap]"), "{wrapped}");
    let x_rows = wrapped.lines().filter(|l| l.contains("xxxxxxxxxx")).count();
    assert!(
        x_rows >= 2,
        "wrapped, the long line's tail should paint on the row below \
         instead of staying hidden off-screen:\n{wrapped}"
    );

    // F3 again turns it back off, collapsing the line to one row again.
    driver.press_named(NamedKey::F(3));
    let unwrapped = driver.screen();
    assert!(!unwrapped.contains("[wrap]"), "{unwrapped}");
    let x_rows = unwrapped
        .lines()
        .filter(|l| l.contains("xxxxxxxxxx"))
        .count();
    assert_eq!(x_rows, 1, "{unwrapped}");
}

#[test]
fn editor_widget_click_on_a_wrapped_continuation_row_lands_on_the_right_buffer_line() {
    let mut driver = editor_driver();
    focus_editor(&mut driver);
    driver.type_char('o');
    let long = "x".repeat(80);
    for c in long.chars() {
        driver.type_char(c);
    }
    driver.press_named(NamedKey::Escape);
    driver.press_named(NamedKey::F(3));

    let screen = driver.screen();
    let mut x_rows = screen.lines().enumerate().filter(|(_, l)| l.contains('x'));
    let (_, first_row) = x_rows.next().expect("the wrapped line's first row paints");
    let (cont_y, cont_row) = x_rows
        .next()
        .expect("the wrapped line's continuation row paints below it");
    let first_seg_len = first_row.chars().filter(|&c| c == 'x').count();
    let cont_x = cont_row
        .chars()
        .position(|c| c == 'x')
        .expect("continuation row has text") as f32;

    // Clicks 5 characters into the continuation segment — a buggy
    // `line = scroll_top + row` would land this on whatever buffer
    // line happens to sit at that screen row instead of the wrapped
    // line's own buffer index.
    driver.click(cont_x + 5.0, cont_y as f32);
    let sel = *driver.app().editor.selections().expect("view").primary();
    assert_eq!(
        sel.head.line, 1,
        "a click on the wrapped line's continuation row must resolve to its own buffer line:\n{screen}"
    );
    assert_eq!(
        sel.head.col,
        first_seg_len + 5,
        "the column must be relative to the whole buffer line, including the first segment's length:\n{screen}"
    );
}

/// Vim's `gj`/`gk` move by screen line: on a word-wrapped line they step
/// onto its continuation row and back, staying on the same buffer line,
/// where `j`/`k` would leave it — and `g0`/`g$` land on the ends of the
/// screen line the cursor is on, not the buffer line's.
#[test]
fn editor_widget_vim_gj_gk_move_by_screen_line_on_a_wrapped_line() {
    let mut driver = editor_driver();
    focus_editor(&mut driver);
    driver.type_char('o');
    let long = "x".repeat(80);
    for c in long.chars() {
        driver.type_char(c);
    }
    driver.press_named(NamedKey::Escape);
    driver.press_named(NamedKey::F(3));
    let screen = driver.screen();
    let first_row = screen
        .lines()
        .find(|l| l.contains('x'))
        .unwrap_or_else(|| panic!("the wrapped line paints:\n{screen}"));
    let first_seg_len = first_row.chars().filter(|&c| c == 'x').count();
    assert!(first_seg_len < 80, "the long line must wrap:\n{screen}");

    let head = |driver: &TuiDriver<quadraui::app::Run<editor_widget_ex::EditorDemo>>| {
        driver
            .app()
            .editor
            .selections()
            .expect("view")
            .primary()
            .head
    };
    let keys = |driver: &mut TuiDriver<quadraui::app::Run<editor_widget_ex::EditorDemo>>,
                keys: &str| {
        for c in keys.chars() {
            driver.type_char(c);
        }
    };

    keys(&mut driver, "03l");
    assert_eq!((head(&driver).line, head(&driver).col), (1, 3));

    keys(&mut driver, "gj");
    assert_eq!(
        (head(&driver).line, head(&driver).col),
        (1, first_seg_len + 3),
        "gj lands on the continuation row, same screen column:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains(&format!("Ln 2, Col {}", first_seg_len + 4)),
        "{}",
        driver.screen()
    );

    keys(&mut driver, "g0");
    assert_eq!(
        head(&driver).col,
        first_seg_len,
        "g0: start of the screen line"
    );
    keys(&mut driver, "gk");
    assert_eq!((head(&driver).line, head(&driver).col), (1, 0));
    keys(&mut driver, "g$");
    assert_eq!(
        head(&driver).col,
        first_seg_len - 1,
        "g$: end of the screen line"
    );

    keys(&mut driver, "gk");
    assert_eq!(
        head(&driver).line,
        0,
        "gk off the first row leaves the line"
    );
    keys(&mut driver, "gjgj");
    assert_eq!(
        head(&driver).line,
        1,
        "still on the wrapped line's second row"
    );

    // Wrap off, the long line is one screen line: `gj` leaves it.
    driver.press_named(NamedKey::F(3));
    keys(&mut driver, "0gj");
    assert_eq!(head(&driver).line, 2, "{}", driver.screen());
}

#[test]
fn editor_widget_paints_vim_visual_selections() {
    let mut driver = editor_driver();
    focus_editor(&mut driver);
    let first = driver.find_bounds("fn main").expect("first line");
    let (x, y) = (first.x as u16, first.y as u16);
    let bg_at = |driver: &TuiDriver<_>, cx: u16, cy: u16| driver.style_at(cx, cy).expect("cell").bg;
    // `main`, on the cursor's own line but never selected below: whatever
    // background the cursor line paints without a selection.
    let unselected = bg_at(&driver, x + 5, y);

    // `vll` selects `fn ` inclusively and paints it with the selection
    // background; `main` past it keeps the line's own background.
    for c in "vll".chars() {
        driver.type_char(c);
    }
    assert!(
        driver.screen_contains("-- Visual --"),
        "{}",
        driver.screen()
    );
    let selected = bg_at(&driver, x, y);
    assert_ne!(selected, unselected, "{}", driver.screen());
    // Column 1 is inside the selection too; column 2 is its head, which
    // paints as the block cursor on top of it.
    assert_eq!(bg_at(&driver, x + 1, y), selected, "{}", driver.screen());
    assert_eq!(bg_at(&driver, x + 5, y), unselected, "{}", driver.screen());

    // `<Esc>` drops the selection back to Normal mode's own paint.
    driver.press_named(NamedKey::Escape);
    assert!(
        driver.screen_contains("-- Normal --"),
        "{}",
        driver.screen()
    );
    assert_ne!(bg_at(&driver, x + 1, y), selected, "{}", driver.screen());

    // `Vj` paints both whole lines, the second line's text included, and
    // not the line after them.
    driver.type_char('V');
    driver.type_char('j');
    assert!(
        driver.screen_contains("-- VisualLine --"),
        "{}",
        driver.screen()
    );
    let second = driver.find_bounds("let greeting").expect("second line");
    assert_eq!(
        bg_at(&driver, second.x as u16 + 4, second.y as u16),
        selected,
        "{}",
        driver.screen()
    );
    let third = driver.find_bounds("println").expect("third line");
    assert_ne!(
        bg_at(&driver, third.x as u16 + 1, third.y as u16),
        selected,
        "{}",
        driver.screen()
    );

    // An operator on the selection applies to it and leaves Visual mode.
    driver.type_char('d');
    assert!(
        !driver.screen_contains("let greeting"),
        "{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("-- Normal --"),
        "{}",
        driver.screen()
    );
}

#[test]
fn editor_widget_selects_with_a_drag_and_shift_arrows() {
    let mut driver = editor_driver();
    let line = driver.find_bounds("let greeting").expect("second line");
    let (x, y) = (line.x, line.y);
    // Dragging across `let` selects it and paints the selection background.
    driver.drag(x, y, x + 3.0, y);
    let sel = *driver.app().editor.selections().expect("view").primary();
    assert_eq!((sel.anchor.line, sel.head.line), (1, 1));
    assert_eq!(sel.head.col - sel.anchor.col, 3, "{sel:?}");
    let selected = driver.style_at(x as u16 + 1, y as u16).expect("cell");
    let plain = driver.style_at(x as u16 + 8, y as u16).expect("cell");
    assert_ne!(selected.bg, plain.bg, "{}", driver.screen());

    // Shift+Right extends a selection in VS Code keys.
    driver.press_named(NamedKey::F(2));
    // A click away from `(x, y)` first, so the next click there doesn't
    // land inside `DoubleClickDetector`'s window of the drag's own
    // `MouseDown` at that exact position and fold into a double-click
    // (which now selects the word instead of just placing the cursor).
    driver.click(x + 20.0, y);
    driver.click(x, y);
    for _ in 0..2 {
        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Right),
            modifiers: Modifiers {
                shift: true,
                ..Modifiers::default()
            },
            repeat: false,
        });
    }
    let sel = *driver.app().editor.selections().expect("view").primary();
    assert_eq!(sel.head.col - sel.anchor.col, 2, "{sel:?}");
    let selected = driver.style_at(x as u16 + 1, y as u16).expect("cell");
    assert_ne!(selected.bg, plain.bg, "{}", driver.screen());
}

#[test]
fn editor_widget_double_click_selects_the_word() {
    let mut driver = editor_driver();
    let word = driver.find_bounds("greeting").expect("second line word");
    let unselected = driver.find_bounds("fn main").expect("first line");
    let plain = driver
        .style_at(unselected.x as u16, unselected.y as u16)
        .expect("cell");

    // A double-click inside the word selects just that word, not the
    // `let ` before it or the ` = "hello";` after it.
    driver.double_click(word.x + 2.0, word.y);
    let sel = *driver.app().editor.selections().expect("view").primary();
    assert_eq!((sel.anchor.line, sel.head.line), (1, 1), "{sel:?}");
    assert_eq!(
        sel.anchor.col, 8,
        "{sel:?}: should anchor at \"greeting\"'s start"
    );
    assert_eq!(
        sel.head.col, 16,
        "{sel:?}: should extend to \"greeting\"'s end"
    );
    let selected = driver
        .style_at(word.x as u16 + 1, word.y as u16)
        .expect("cell");
    assert_ne!(selected.bg, plain.bg, "{}", driver.screen());
}

#[test]
fn editor_widget_switches_keymap_and_keeps_editing() {
    let mut driver = editor_driver();
    focus_editor(&mut driver);
    driver.press_named(NamedKey::F(2));
    assert!(driver.screen_contains("[vscode]"), "{}", driver.screen());
    // VS Code keys type straight away, with no Insert mode.
    driver.type_char('X');
    assert!(driver.app().editor.text().contains('X'));
    assert!(driver.screen_contains("X"), "{}", driver.screen());
    driver.ctrl_char('z');
    assert_eq!(driver.app().editor.text(), editor_widget_ex::SAMPLE);
    driver.press_named(NamedKey::F(2));
    assert!(driver.screen_contains("[vim]"), "{}", driver.screen());
    driver.ctrl_char('q');
    assert!(driver.exited(), "Ctrl-Q quits");
}

/// Types `:` + `command` + Enter into the focused vim editor.
fn run_ex_command(
    driver: &mut TuiDriver<quadraui::app::Run<editor_widget_ex::EditorDemo>>,
    command: &str,
) {
    driver.type_char(':');
    for c in command.chars() {
        driver.type_char(c);
    }
    driver.press_named(NamedKey::Enter);
}

#[test]
fn editor_widget_set_keymap_ex_command_switches_and_the_status_line_shows_it() {
    let mut driver = editor_driver();
    focus_editor(&mut driver);
    assert!(
        driver.screen_contains("[vim] -- Normal --"),
        "{}",
        driver.screen()
    );
    run_ex_command(&mut driver, "set keymap=vscode");
    assert_eq!(driver.app().editor.keymap_name(), "vscode");
    assert!(driver.screen_contains("[vscode]"), "{}", driver.screen());
    // VS Code keys type straight away.
    driver.type_char('X');
    assert!(driver.app().editor.text().contains('X'));
}

#[test]
fn editor_widget_set_keymap_toggle_and_query_through_the_ex_prompt() {
    let mut driver = TuiDriver::new(
        quadraui::app::Run::new(editor_widget_ex::EditorDemo::new()),
        120,
        12,
    );
    focus_editor(&mut driver);
    run_ex_command(&mut driver, "set keymap?");
    assert_eq!(
        driver.app().editor.keymap_name(),
        "vim",
        "query never switches"
    );
    assert!(driver.screen_contains("keymap=vim"), "{}", driver.screen());
    run_ex_command(&mut driver, "set keymap!");
    assert_eq!(driver.app().editor.keymap_name(), "vscode");
    assert!(driver.screen_contains("[vscode]"), "{}", driver.screen());
}

#[test]
fn editor_widget_starts_with_the_resolved_startup_keymap() {
    let mut driver = TuiDriver::new(
        quadraui::app::Run::new(editor_widget_ex::EditorDemo::with_startup_keymap("vscode")),
        60,
        12,
    );
    assert!(driver.screen_contains("[vscode]"), "{}", driver.screen());
    // A runtime switch changes this session only.
    focus_editor(&mut driver);
    driver.press_named(NamedKey::F(2));
    assert!(
        driver.screen_contains("[vim] -- Normal --"),
        "{}",
        driver.screen()
    );
}

/// Presses `key` the way a real terminal reports an uppercase letter —
/// `shift: true` alongside the already-uppercase glyph, per
/// `quadraui::tui::events::normalise_char_shift` — rather than
/// `TuiDriver::type_char`'s bare "no modifiers" press, which no real
/// backend ever sends for an uppercase letter.
fn press_shifted_char<D: quadraui::testing::DriverInput>(driver: &mut D, key: char) -> Reaction {
    driver.dispatch(UiEvent::KeyPressed {
        key: Key::Char(key),
        modifiers: Modifiers {
            shift: true,
            ..Modifiers::default()
        },
        repeat: false,
    })
}

#[test]
fn editor_widget_user_mapping_runs_a_command_and_unmap_clears_it() {
    let mut driver = editor_driver();
    focus_editor(&mut driver);
    assert!(driver.screen_contains("fn main"), "{}", driver.screen());

    // `:map n Q :d` binds `Q` — a key `quadraui-vim`'s own Normal-mode
    // grammar has no binding for — to delete the cursor's line.
    driver.type_char(':');
    for c in "map n Q :d".chars() {
        driver.type_char(c);
    }
    driver.press_named(NamedKey::Enter);

    // Pressed as a real terminal reports uppercase `Q` — `shift: true`
    // alongside the glyph — not `type_char`'s unmodified press, which
    // would miss the lhs/pressed-key shift mismatch this guards against.
    press_shifted_char(&mut driver, 'Q');
    assert!(
        !driver.screen_contains("fn main"),
        "the mapped key should run `:d` on the cursor's line:\n{}",
        driver.screen()
    );
    assert!(
        !driver.app().editor.text().contains("fn main"),
        "{}",
        driver.app().editor.text()
    );

    // `:unmap n Q` removes the binding; pressing the now-unmapped `Q`
    // again is a no-op rather than falling through to `:d` a second time.
    let before_unmap = driver.app().editor.text();
    driver.type_char(':');
    for c in "unmap n Q".chars() {
        driver.type_char(c);
    }
    driver.press_named(NamedKey::Enter);

    press_shifted_char(&mut driver, 'Q');
    assert_eq!(
        driver.app().editor.text(),
        before_unmap,
        "an unmapped Q should change nothing"
    );
}

/// `UiEvent::ClipboardPaste` — a terminal's bracketed paste, or the
/// runtime's own Ctrl-V/Cmd-V interception ahead of this widget — inserts
/// at the cursor in VS Code mode, vim's Normal mode and vim's Insert
/// mode alike, since it bypasses either keymap's own paste grammar
/// entirely. Dispatched directly here rather than through a real OS
/// clipboard (see `quadraui/docs/CLIPBOARD.md`: that leg is operator-
/// verified only, not something a headless driver test can assert on).
#[test]
fn editor_widget_clipboard_paste_inserts_in_vscode_mode() {
    let mut driver = TuiDriver::new(
        quadraui::app::Run::new(editor_widget_ex::EditorDemo::with_startup_keymap("vscode")),
        60,
        12,
    );
    focus_editor(&mut driver);
    driver.dispatch(UiEvent::ClipboardPaste("PASTED".to_string()));
    assert!(driver.app().editor.text().starts_with("PASTED"));
    assert!(driver.screen_contains("PASTED"), "{}", driver.screen());
}

#[test]
fn editor_widget_clipboard_paste_inserts_in_vim_normal_mode() {
    let mut driver = editor_driver();
    focus_editor(&mut driver);
    assert!(
        driver.screen_contains("-- Normal --"),
        "starts in vim's Normal mode:\n{}",
        driver.screen()
    );
    driver.dispatch(UiEvent::ClipboardPaste("PASTED".to_string()));
    assert!(driver.app().editor.text().starts_with("PASTED"));
    assert!(driver.screen_contains("PASTED"), "{}", driver.screen());
}

#[test]
fn editor_widget_clipboard_paste_inserts_in_vim_insert_mode() {
    let mut driver = editor_driver();
    focus_editor(&mut driver);
    driver.type_char('i');
    assert!(
        driver.screen_contains("-- Insert --"),
        "{}",
        driver.screen()
    );
    driver.dispatch(UiEvent::ClipboardPaste("PASTED".to_string()));
    assert!(driver.app().editor.text().starts_with("PASTED"));
    assert!(
        driver.screen_contains("-- Insert --"),
        "a paste mid-session doesn't close vim's own Insert undo group:\n{}",
        driver.screen()
    );
    // The rest of the Insert session still types normally afterward.
    for c in "!!".chars() {
        driver.type_char(c);
    }
    assert!(driver.app().editor.text().starts_with("PASTED!!"));
}

/// An in-memory clipboard standing in for the system one, shared by the
/// runtime's Ctrl-V interception and the editor's own OS clipboard leg.
#[derive(Default)]
struct FakeClipboard {
    contents: std::cell::RefCell<Option<String>>,
}

impl quadraui::backend::Clipboard for FakeClipboard {
    fn read_text(&self) -> Option<String> {
        self.contents.borrow().clone()
    }

    fn write_text(&self, text: &str) {
        *self.contents.borrow_mut() = Some(text.to_string());
    }
}

/// VS Code's `Ctrl+C` with no selection copies the whole line; the
/// runtime intercepts the following `Ctrl+V` and hands the editor the
/// clipboard text as `UiEvent::ClipboardPaste`, which must still paste it
/// as a whole line above the cursor's line, not spliced in mid-line.
#[test]
fn editor_widget_vscode_whole_line_copy_pastes_as_a_line_through_the_runtime() {
    let fake = std::rc::Rc::new(FakeClipboard::default());
    quadraui::app::install_os_clipboard(fake.clone());
    let mut driver = TuiDriver::new(
        quadraui::app::Run::new(editor_widget_ex::EditorDemo::with_startup_keymap("vscode")),
        60,
        12,
    );
    assert!(driver.install_clipboard(fake.clone()));
    focus_editor(&mut driver);
    driver.press_named(NamedKey::Down);
    for _ in 0..4 {
        driver.press_named(NamedKey::Right);
    }

    driver.ctrl_char('c');
    assert_eq!(
        fake.contents.borrow().as_deref(),
        Some("    let greeting = \"hello\";\n"),
        "Ctrl+C with no selection copies the whole cursor line"
    );

    driver.ctrl_char('v');
    assert_eq!(
        driver.app().editor.text(),
        "fn main() {\n    let greeting = \"hello\";\n    let greeting = \"hello\";\n    \
         println!(\"{greeting}\");\n}\n",
        "the copied line lands whole, above the cursor's line"
    );
    let rows = driver
        .screen()
        .lines()
        .filter(|l| l.contains("let greeting"))
        .count();
    assert_eq!(rows, 2, "{}", driver.screen());
}

// ─── EditorEmbedApp: EditorWidget in a plain AppLogic host (no View) ───────

/// Clicking a top-level menu label opens its dropdown — the painted File
/// menu reaching `AppMenu::handle_ui_event`, independent of the editor
/// below it.
#[test]
fn editor_embed_file_menu_opens_its_dropdown() {
    let mut driver = TuiDriver::new(EditorEmbedApp::new(), 80, 20);
    let (x, y) = driver
        .find("File")
        .unwrap_or_else(|| panic!("File menu label should be painted:\n{}", driver.screen()));
    driver.click(x, y);
    assert!(
        driver.screen_contains("Open"),
        "clicking File should open its dropdown:\n{}",
        driver.screen()
    );
}

/// File/Open swaps in the second sample buffer through
/// `EditorWidget::set_text`, the host's own job — the editor itself
/// never touches storage.
#[test]
fn editor_embed_open_swaps_the_sample_buffer() {
    let mut driver = TuiDriver::new(EditorEmbedApp::new(), 80, 20);
    assert!(driver.screen_contains("greeting"), "{}", driver.screen());

    let (x, y) = driver.find("File").expect("File menu label painted");
    driver.click(x, y);
    let (x, y) = driver.find("Open").expect("Open item painted");
    driver.click(x, y);

    assert!(
        driver.screen_contains("helper"),
        "File/Open should swap in the second sample buffer:\n{}",
        driver.screen()
    );
    assert!(!driver.screen_contains("greeting"), "{}", driver.screen());
}

/// File/Save reads `EditorWidget::text` and reports its length — this
/// host's own "save", with no file I/O inside the widget.
#[test]
fn editor_embed_save_reports_the_document_length() {
    let mut driver = TuiDriver::new(EditorEmbedApp::new(), 80, 20);
    let len = driver.app().editor.text().len();

    let (x, y) = driver.find("File").expect("File menu label painted");
    driver.click(x, y);
    let (x, y) = driver.find("Save").expect("Save item painted");
    driver.click(x, y);

    assert!(
        driver.screen_contains(&format!("saved {len} chars")),
        "{}",
        driver.screen()
    );
}

/// Edit/Find drives `EditorWidget::find` by id, independent of the
/// active (vim) keymap, and selects the match it lands on.
#[test]
fn editor_embed_find_selects_a_match_and_reports_its_position() {
    let mut driver = TuiDriver::new(EditorEmbedApp::new(), 80, 20);

    let (x, y) = driver.find("Edit").expect("Edit menu label painted");
    driver.click(x, y);
    let (x, y) = driver.find("Find").expect("Find item painted");
    driver.click(x, y);

    assert!(
        driver.screen_contains("found at"),
        "Edit/Find should report where it landed:\n{}",
        driver.screen()
    );
}

/// View/Toggle runs the `"keymap.toggle"` command by id
/// (`EditorWidget::run_command`), switching from vim to VS Code keys.
#[test]
fn editor_embed_view_toggle_switches_the_keymap() {
    let mut driver = TuiDriver::new(EditorEmbedApp::new(), 80, 20);
    assert_eq!(driver.app().editor.keymap_name(), "vim");

    let (x, y) = driver.find("View").expect("View menu label painted");
    driver.click(x, y);
    let (x, y) = driver.find("Toggle").expect("Toggle item painted");
    driver.click(x, y);

    assert_eq!(driver.app().editor.keymap_name(), "vscode");
    assert!(
        driver.screen_contains("keymap: vscode"),
        "{}",
        driver.screen()
    );
}

/// A key the menu doesn't consume reaches the editor through
/// `EditorWidget::handle_ui_event` — this host's one call for routing
/// an event with no `View`/`FrameTree` of its own.
#[test]
fn editor_embed_keys_reach_the_editor_through_handle_ui_event() {
    let mut driver = TuiDriver::new(EditorEmbedApp::new(), 80, 20);
    driver.type_char('i');
    driver.type_char('x');
    assert!(
        driver.app().editor.text().starts_with("xfn main"),
        "typing after 'i' should insert through handle_ui_event: {:?}",
        driver.app().editor.text()
    );
}

/// `Ctrl-Q` quits, same convention as every other `EditorWidget` demo.
#[test]
fn editor_embed_ctrl_q_exits() {
    let mut driver = TuiDriver::new(EditorEmbedApp::new(), 80, 20);
    driver.ctrl_char('q');
    assert!(driver.exited(), "Ctrl-Q should exit the embed demo");
}

/// A click inside the editor's own rect reaches `EditorWidget` through
/// `handle_ui_event`'s pointer translation (no `View`/`FrameTree` of its
/// own resolves it first) and places the cursor where it landed.
#[test]
fn editor_embed_click_inside_the_editor_moves_the_cursor() {
    let mut driver = TuiDriver::new(EditorEmbedApp::new(), 80, 20);
    let (x, y) = driver
        .find("greeting")
        .unwrap_or_else(|| panic!("\"greeting\" should be painted:\n{}", driver.screen()));
    driver.click(x, y);
    let head = driver
        .app()
        .editor
        .selections()
        .expect("a session view")
        .primary()
        .head;
    assert_eq!(
        (head.line, head.col),
        (1, 8),
        "clicking \"greeting\" should place the cursor on its first \
         character:\n{}",
        driver.screen()
    );
}

/// A wheel gesture over the editor's own rect scrolls it, through the
/// same pointer translation — `Editor::handle`'s own wheel arm carries no
/// bounds check of its own, so `handle_ui_event_at` applies one before
/// routing it there.
#[test]
fn editor_embed_wheel_scroll_moves_the_viewport() {
    let mut driver = TuiDriver::new(EditorEmbedApp::new(), 80, 20);
    let lines: Vec<String> = (0..40).map(|n| format!("line{n}")).collect();
    driver.app_mut().editor.set_text(&lines.join("\n"));
    driver.render();
    assert!(driver.screen_contains("line0"), "{}", driver.screen());

    // Inside the editor's own rect (below the menu bar's row 0, above
    // the status bar's last row) — a position the demo's own
    // `editor_rect` would place a real pointer at.
    for _ in 0..15 {
        driver.dispatch(UiEvent::Scroll {
            widget: None,
            delta: quadraui::ScrollDelta { x: 0.0, y: -1.0 },
            position: Point::new(5.0, 5.0),
        });
    }

    assert!(
        !driver.screen_contains("line0"),
        "scrolling down should move \"line0\" off the top of the viewport:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("line39"),
        "scrolling down far enough should reach the document's last line:\n{}",
        driver.screen()
    );
}

// ─── EditorDecorationsDemo: quadraui_editor::decorations through EditorWidget ──

fn editor_decorations_driver(
) -> TuiDriver<quadraui::app::Run<editor_decorations_ex::EditorDecorationsDemo>> {
    TuiDriver::new(
        quadraui::app::Run::new(editor_decorations_ex::EditorDecorationsDemo::new()),
        40,
        8,
    )
}

#[test]
fn editor_decorations_paint_and_shift_with_an_edit_above_them() {
    let mut driver = editor_decorations_driver();
    // The two `click()`s below land a row apart but inside the double-click
    // detector's 1.5-cell radius — without this they'd fold into a
    // double-click (word-select) instead of two plain single clicks.
    driver.set_double_click_folding(false);
    let theme = quadraui::Theme::default();
    let find =
        |driver: &TuiDriver<quadraui::app::Run<editor_decorations_ex::EditorDecorationsDemo>>,
         needle: &str| {
            let (x, y) = driver
                .find(needle)
                .unwrap_or_else(|| panic!("{needle:?} painted"));
            (x as u16, y as u16)
        };

    // Clicking the open brace both focuses the editor and places the
    // cursor on it — `Editor::bracket_match_positions` needs it there,
    // and `EditorDecorationsDemo::new`'s own seeded cursor doesn't
    // survive a later click moving it anyway.
    let (brace_x, brace_row) = find(&driver, "{");
    driver.click(brace_x as f32, brace_row as f32);

    assert!(driver.screen_contains("●"), "{}", driver.screen());
    let (_, bad_row) = find(&driver, "bad");
    let (_, ok_row) = find(&driver, "ok");
    let (close_x, close_row) = find(&driver, "}");

    assert_eq!(
        driver.style_at(0, bad_row).expect("gutter cell").fg,
        quadraui::tui::ratatui_color(theme.diagnostic_error),
        "the diagnostic's own gutter glyph before the edit"
    );
    assert_eq!(
        driver.style_at(0, ok_row).expect("gutter cell").fg,
        quadraui::tui::ratatui_color(theme.git_modified),
        "the gutter sign's own line-number tint before the edit"
    );
    // The open brace itself is under the block cursor, which paints its
    // own `theme.cursor` background over whatever's there — the close
    // brace is the one cell that shows the bracket-match tint unmasked.
    assert_eq!(
        driver.style_at(close_x, close_row).expect("brace cell").bg,
        quadraui::tui::ratatui_color(theme.bracket_match_bg),
        "the bracket-match highlight on the close brace before the edit"
    );

    // vim `O` opens a new, empty line above the cursor's own line (the
    // cursor starts parked on the opening brace) — every line below,
    // and every decoration anchored to one, shifts down by one.
    driver.type_char('O');
    driver.press_named(NamedKey::Escape);

    let (_, bad_row_after) = find(&driver, "bad");
    let (_, ok_row_after) = find(&driver, "ok");
    assert_eq!(
        bad_row_after,
        bad_row + 1,
        "the diagnostic's own line moved down by one"
    );
    assert_eq!(
        ok_row_after,
        ok_row + 1,
        "the gutter sign's own line moved down by one"
    );
    assert_eq!(
        driver.style_at(0, bad_row_after).expect("gutter cell").fg,
        quadraui::tui::ratatui_color(theme.diagnostic_error),
        "the diagnostic followed the text it's anchored to"
    );
    assert_eq!(
        driver.style_at(0, ok_row_after).expect("gutter cell").fg,
        quadraui::tui::ratatui_color(theme.git_modified),
        "the gutter sign followed the text it's anchored to"
    );

    // Bracket match is a pure function of the cursor position, not an
    // anchored layer — clicking back onto the (now-shifted) open brace
    // re-finds the same pair one row lower than before.
    let (brace_x_after, brace_row_after) = find(&driver, "{");
    let (close_x_after, close_row_after) = find(&driver, "}");
    assert_eq!(brace_row_after, brace_row + 1);
    assert_eq!(close_row_after, close_row + 1);
    driver.click(brace_x_after as f32, brace_row_after as f32);
    assert_eq!(
        driver
            .style_at(close_x_after, close_row_after)
            .expect("brace cell")
            .bg,
        quadraui::tui::ratatui_color(theme.bracket_match_bg),
        "its match followed the close brace to its own new line"
    );
}

// ─── DbClientApp: Beekeeper-Studio-shaped SQL client showcase ──────────────
//
// One end-to-end pass over the shape the showcase exists to prove: the
// chrome (sidebar connection picker + tree, tab strip, SQL editor, results
// table, toolbar, status bar) all paint cleanly on the initial screen —
// including the sidebar header's `ComboBox` field and, with the dialog
// open, the `NumberInput` stepper — the New Connection dialog's
// `RadioGroup`/`NumberInput` fields paint and the radio group can be
// changed by a real click (not just by mutating `new_conn_type_idx`
// directly), every field "Connect" collects actually lands in the
// connection it adds (not just the name), and the Ctrl+K `Palette` overlay
// lists at least one real action. Coordinates are never hardcoded — every
// click target comes from `TuiDriver::find`, per this file's own
// convention.
#[test]
fn db_client_app_shell_dialog_and_palette_round_trip() {
    let app = DbClientApp::new();
    let config = app.config();
    let mut driver = driver_with_shell(app, config, 120, 40);

    // ── Initial screen: sidebar, tabs, editor, results, toolbar, status ──
    let initial = driver.screen();
    assert!(
        initial.contains("Local Postgres"),
        "sidebar should show the first connection:\n{initial}"
    );
    assert!(
        initial.contains("users"),
        "sidebar should show the active table (and the activated tab):\n{initial}"
    );
    assert!(
        initial.contains("users×"),
        "tab strip should show the initial users tab:\n{initial}"
    );
    assert!(
        initial.contains("SELECT"),
        "SQL editor should show the seeded query for the active table:\n{initial}"
    );
    assert!(
        initial.contains("Ada Lovelace"),
        "results table should show mock row data for the active table:\n{initial}"
    );
    assert!(
        initial.contains("Run") && initial.contains("Format") && initial.contains("Save"),
        "toolbar should show its action buttons:\n{initial}"
    );
    assert!(
        initial.contains("Auto-run"),
        "Auto-run should paint as the toolbar's own toggled action button:\n{initial}"
    );
    assert!(
        initial.contains("rows") && initial.contains("Ln"),
        "status bar should report row count and cursor position:\n{initial}"
    );
    assert!(
        initial.contains("┌Local Postgres"),
        "the sidebar header's active-connection ComboBox field must keep \
         its own left border — the field's text paints inset from it, not \
         straight over the opening corner:\n{initial}"
    );
    assert!(
        initial.contains("Format  ]") && initial.contains("New Conn") && initial.contains("Export"),
        "the bordered action group must close after Format, with New Conn \
         and Export as plain buttons beside it (the Electron reference \
         borders only Save/Run/Auto-run/Format) and nothing clipped at a \
         120-column width:\n{initial}"
    );

    // ── Ctrl+N: New Connection dialog — RadioGroup + NumberInput fields ──
    let reaction = driver.ctrl_char('n');
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "Ctrl+N opening the dialog must redraw"
    );
    let dialog = driver.screen();
    assert!(
        dialog.contains("New Connection"),
        "dialog title should show:\n{dialog}"
    );
    assert!(
        dialog.contains("SQLite") && dialog.contains("Postgres") && dialog.contains("MySQL"),
        "the connection-type RadioGroup's options should all paint:\n{dialog}"
    );
    assert!(
        dialog.contains("5432"),
        "the port NumberInput's default value should paint:\n{dialog}"
    );
    assert!(
        dialog.contains("5432 +-"),
        "the port NumberInput's stepper must paint as a clean value + \
         `+`/`-` control, not fragmented box-drawing:\n{dialog}"
    );
    assert!(
        dialog.contains("Use SSL"),
        "the SSL toggle field should paint:\n{dialog}"
    );
    assert!(
        dialog.contains("(\u{2022}) Postgres"),
        "Postgres should start selected (new_conn_type_idx defaults to 1):\n{dialog}"
    );
    assert!(
        !dialog.contains("└────│") && !dialog.contains("─────│ Host"),
        "the dialog's backdrop must blank the sidebar/editor chrome behind \
         it across its own row band, not let it bleed in beside the \
         dialog's own border:\n{dialog}"
    );

    // A real click on the MySQL radio option must change the selection —
    // proving the click round-trips through `FormEvent::RadioChanged` to
    // `DbClientApp::apply_new_connection_form_event`, not just that the
    // option painted.
    let (x, y) = driver
        .find("MySQL")
        .unwrap_or_else(|| panic!("MySQL radio option should be painted:\n{}", driver.screen()));
    driver.click(x, y);
    let after_click = driver.screen();
    assert!(
        after_click.contains("(\u{2022}) MySQL"),
        "clicking the MySQL option should select it:\n{after_click}"
    );
    assert!(
        !after_click.contains("(\u{2022}) Postgres"),
        "selecting MySQL should deselect Postgres:\n{after_click}"
    );

    // Toggle SSL on, name the connection, and press Connect — every field
    // the dialog collected (name, type, host, port, SSL) must show up in
    // the connection "Connect" adds, not just the name.
    let (x, y) = driver
        .find("Use SSL")
        .unwrap_or_else(|| panic!("SSL toggle should be painted:\n{}", driver.screen()));
    driver.click(x, y);
    let (x, y) = driver.find("My database").unwrap_or_else(|| {
        panic!(
            "Name field placeholder should be painted:\n{}",
            driver.screen()
        )
    });
    driver.click(x, y);
    for c in "Analytics 2".chars() {
        driver.type_char(c);
    }
    let (x, y) = driver
        .find("Connect ]")
        .unwrap_or_else(|| panic!("Connect button should be painted:\n{}", driver.screen()));
    driver.click(x, y);
    let connected = driver.screen();
    assert!(
        connected.contains("Analytics 2 (MySQL localhost:5432, SSL)"),
        "the new connection's label must carry the type, host, port and \
         SSL flag the dialog collected, not just its name:\n{connected}"
    );
    assert!(
        !connected.contains("New Connection"),
        "Connect must close the dialog:\n{connected}"
    );

    // ── Ctrl+K: command palette lists real actions ──────────────────────
    let reaction = driver.ctrl_char('k');
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "Ctrl+K opening the palette must redraw"
    );
    let palette = driver.screen();
    assert!(
        palette.contains("Go to anywhere"),
        "palette header should show:\n{palette}"
    );
    assert!(
        palette.contains("Run query"),
        "palette should list at least the 'Run query' action:\n{palette}"
    );
}

/// Ctrl+K's "Compare schema..." must target whatever table the active
/// query tab is showing, never a hardcoded name — the real bug the
/// Electron reference found and fixed for this same command (it used to
/// always diff "users" regardless of context). The app starts on
/// "orders" here (not the "users" the app opens by default) precisely
/// so a hardcoded "users" would make this test fail.
#[test]
fn db_client_app_palette_compare_schema_targets_the_active_table() {
    let app = DbClientApp::new();
    let config = app.config();
    let mut driver = driver_with_shell(app, config, 120, 40);

    let (x, y) = driver
        .find("orders")
        .unwrap_or_else(|| panic!("sidebar should list 'orders':\n{}", driver.screen()));
    driver.double_click(x, y);
    assert!(
        driver.screen_contains("SELECT * FROM orders"),
        "double-clicking the sidebar row should open 'orders' as the \
         active query tab:\n{}",
        driver.screen()
    );

    driver.ctrl_char('k');
    let (x, y) = driver.find("Compare schema...").unwrap_or_else(|| {
        panic!(
            "palette should list the Compare schema action:\n{}",
            driver.screen()
        )
    });
    // Clicking the row both selects it and (click-to-focus) gives the
    // palette keyboard focus, so the following Enter confirms it.
    driver.click(x, y);
    driver.press_named(NamedKey::Enter);

    let screen = driver.screen();
    assert!(
        screen.contains("Diff: orders"),
        "confirming Compare schema... should open a tab named for the \
         active query tab's own table ('orders'), not a hardcoded one:\n{screen}"
    );
    assert!(
        screen.contains("Local Postgres"),
        "the diff should label the mock connection that owns 'orders':\n{screen}"
    );
}

/// The schema-diff tab shows a real "Comparing X — A vs B" caption above
/// the diff grid, matching the Electron reference's own
/// `.schema-diff__header` -- confirmed as a real, missing gap this test
/// closes (quadraui#3375 follow-up audit).
#[test]
fn db_client_app_schema_diff_shows_a_comparing_caption() {
    let app = DbClientApp::new();
    let config = app.config();
    let mut driver = driver_with_shell(app, config, 120, 40);

    driver.ctrl_char('k');
    let (x, y) = driver.find("Compare schema...").unwrap();
    driver.click(x, y);
    driver.press_named(NamedKey::Enter);

    let screen = driver.screen();
    assert!(
        screen.contains("Comparing users") && screen.contains("vs"),
        "the schema-diff tab must show a real 'Comparing X — A vs B' \
         caption above the grid, not just the two column headers:\n{screen}"
    );
}

/// The schema diff must match columns *by name*, not diff the two
/// column lists as generic text. A line-based diff pairs any two
/// adjacent removed/added lines as a single "changed" block regardless
/// of whether the columns are actually related -- this app's own mock
/// transform (drop the last column, add two new ones) is exactly that
/// shape, and a naive text diff paired the dropped `created_at` with
/// the unrelated added `updated_at`, both reading as "changed" instead
/// of one real removal and one real addition. This test drives the
/// real tab and inspects the real painted `DiffView` rows directly
/// (color isn't visible in a TUI screen dump), confirming the fix.
#[test]
fn db_client_app_schema_diff_matches_columns_by_name_not_adjacency() {
    let app = DbClientApp::new();
    let rows = DbClientApp::build_schema_diff_rows("users");

    let created_at = rows
        .iter()
        .find(|r| r.left.as_deref().is_some_and(|l| l.contains("created_at")))
        .expect("the dropped created_at column should still appear as its own row");
    assert_eq!(
        created_at.kind,
        quadraui::DiffRowKind::Removed,
        "a dropped column with no real counterpart must read as Removed, \
         not paired with an unrelated added column as Changed: {created_at:?}"
    );
    assert!(
        created_at.right.is_none(),
        "a Removed row must have no right-side content: {created_at:?}"
    );

    let updated_at = rows
        .iter()
        .find(|r| r.right.as_deref().is_some_and(|r| r.contains("updated_at")))
        .expect("the added updated_at column should appear as its own row");
    assert_eq!(
        updated_at.kind,
        quadraui::DiffRowKind::Added,
        "a genuinely new column must read as Added, not paired with an \
         unrelated removed column as Changed: {updated_at:?}"
    );
    assert!(
        updated_at.left.is_none(),
        "an Added row must have no left-side content: {updated_at:?}"
    );

    let name_row = rows
        .iter()
        .find(|r| r.left.as_deref().is_some_and(|l| l.starts_with("name")))
        .expect("the type-changed name column should appear as its own row");
    assert_eq!(
        name_row.kind,
        quadraui::DiffRowKind::Changed,
        "a column whose type actually changed must still read as Changed: {name_row:?}"
    );
    let _ = app;
}

/// Ctrl+K's palette lists "Toggle AI Assistant" and "Open Terminal" --
/// both real, already-working features (reachable via the View menu),
/// just previously missing from the palette's own action list, unlike
/// the Electron reference's own `paletteItems()`.
#[test]
fn db_client_app_palette_lists_ai_toggle_and_terminal() {
    let app = DbClientApp::new();
    let config = app.config();
    let mut driver = driver_with_shell(app, config, 120, 40);

    driver.ctrl_char('k');
    assert!(
        driver.screen_contains("Toggle AI Assistant"),
        "the palette must list Toggle AI Assistant:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("Open Terminal"),
        "the palette must list Open Terminal:\n{}",
        driver.screen()
    );

    let (x, y) = driver.find("Open Terminal").unwrap();
    driver.click(x, y);
    driver.press_named(NamedKey::Enter);
    assert!(
        driver.screen_contains("TERMINAL") || driver.screen_contains("$"),
        "confirming the Open Terminal palette entry must actually open \
         the terminal tab:\n{}",
        driver.screen()
    );
}

/// Ctrl+K's "Open ER diagram" opens a tab rendering every mock table
/// (`users`, `orders`, `order_items`, `products`) as boxes with FK
/// lines between them, plus the "Reset view" affordance — exercising
/// the `Canvas`-based ER diagram's TUI degrade end to end.
#[test]
fn db_client_app_palette_opens_er_diagram_tab_with_table_boxes() {
    let app = DbClientApp::new();
    let config = app.config();
    let mut driver = driver_with_shell(app, config, 120, 40);

    driver.ctrl_char('k');
    let (x, y) = driver.find("Open ER diagram").unwrap_or_else(|| {
        panic!(
            "palette should list the Open ER diagram action:\n{}",
            driver.screen()
        )
    });
    driver.click(x, y);
    driver.press_named(NamedKey::Enter);

    let screen = driver.screen();
    assert!(
        screen.contains("ER Diagram"),
        "the tab strip should show the opened ER diagram tab:\n{screen}"
    );
    assert!(
        screen.contains("users") && screen.contains("orders") && screen.contains("products"),
        "the diagram should render every mock table's title:\n{screen}"
    );
    // Table/connection names alone aren't proof the canvas itself
    // painted anything legible — the sidebar tree shows "users" too, so
    // a regression that collapses the whole diagram into an unreadable
    // smear (confirmed possible: a fixed-magnitude pan/scale floor
    // tuned for a GUI-sized canvas can push every table below a small
    // TUI pane's visible area) would still pass the assertion above.
    // Column names and the key-icon marker only ever come from the
    // canvas itself.
    assert!(
        screen.contains("email") && screen.contains("INTEGER") && screen.contains('🔑'),
        "the diagram's table cards should render legible column rows, \
         not just table titles, even on a small terminal:\n{screen}"
    );
    assert!(
        screen.contains("Reset view"),
        "the reset-view affordance should paint:\n{screen}"
    );

    // No toolbar for this tab kind (it has no SQL to run/format/save) —
    // the Electron reference hides its own toolbar host for exactly
    // this tab kind.
    assert!(
        !screen.contains("Auto-run"),
        "the query toolbar should not paint while the ER diagram tab is active:\n{screen}"
    );
}

/// End-to-end pass over the AI assistant panel + toast notifications:
/// opening the panel via its activity-bar icon, sending a message that
/// triggers one of the canned, keyword-matched replies, confirming the
/// reply's markdown actually rendered (bullets as `•`, not raw `**`/`-`
/// source text), clicking a suggested-query chip with a query tab
/// active and confirming its *exact* SQL lands in the editor, and
/// confirming the confirmation toast appears.
#[test]
fn db_client_app_ai_panel_chip_insert_and_toast() {
    let app = DbClientApp::new();
    let config = app.config();
    let mut driver = driver_with_shell(app, config, 120, 40);

    // ── Open the AI panel via its activity-bar icon ──────────────────────
    let (x, y) = driver.find("A │").unwrap_or_else(|| {
        panic!(
            "AI panel's activity-bar icon should be painted:\n{}",
            driver.screen()
        )
    });
    driver.click(x, y);
    let opened = driver.screen();
    assert!(
        opened.contains("AI ASSISTANT"),
        "the sidebar header should switch to the AI panel's title:\n{opened}"
    );
    assert!(
        opened.contains("demo assistant"),
        "the AI panel's greeting turn should paint:\n{opened}"
    );
    assert!(
        !opened.contains("**"),
        "the greeting's markdown must render (bold), not paint raw '**' source text:\n{opened}"
    );
    assert!(
        !opened.contains("CONNECTIONS"),
        "switching to the AI panel should replace the connection explorer, not show both:\n{opened}"
    );

    // ── Send a message that triggers the "slow query" canned reply ──────
    let (hint_x, hint_y) = driver.find("Enter to send").unwrap_or_else(|| {
        panic!(
            "the AI panel's composer hint should be painted:\n{}",
            driver.screen()
        )
    });
    // One row below the hint is the composer's own input row (click
    // left of its right-aligned Send segment to land inside the input
    // zone, not on Send itself) — same "click to focus, then type"
    // convention the New Connection dialog's own fields already need.
    driver.click(hint_x, hint_y + 2.0);
    for c in "tell me about a slow query".chars() {
        driver.type_char(c);
    }
    assert!(
        driver.screen_contains("tell me"),
        "typed text should render in the AI panel's input box before submit:\n{}",
        driver.screen()
    );
    let reaction = driver.press_named(NamedKey::Enter);
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "submitting the AI message should redraw"
    );
    assert!(
        driver.screen_contains("You") && driver.screen_contains("tell me"),
        "the submitted message should echo as a 'You' turn:\n{}",
        driver.screen()
    );

    // Advance the simulated "thinking" delay to deliver the canned reply.
    for _ in 0..7 {
        driver.tick();
    }

    let replied = driver.screen();
    assert!(
        replied.contains("WHERE"),
        "the 'slow query' canned reply should paint:\n{replied}"
    );
    assert!(
        replied.contains("\u{2022}"),
        "the reply's markdown bullet list must render as a real bullet glyph, \
         not raw '- ' source text:\n{replied}"
    );
    assert!(
        !replied.contains("**"),
        "the reply's bold markdown must render, not paint raw '**' source text:\n{replied}"
    );
    assert!(
        replied.contains("CREATE INDEX"),
        "the first suggested-query chip's label should paint as a real button:\n{replied}"
    );
    assert!(
        replied.contains("EXPLAIN ANALYZE"),
        "the second suggested-query chip's label should paint as a real button:\n{replied}"
    );

    // ── Click the first chip with a query tab active: full SQL lands ────
    // in the editor, and a toast confirms it.
    assert!(
        driver.screen_contains("SELECT * FROM users"),
        "a query tab (seeded for 'users') should be active before the chip click:\n{}",
        driver.screen()
    );
    let (cx, cy) = driver
        .find("CREATE INDEX")
        .unwrap_or_else(|| panic!("the chip button should be clickable:\n{}", driver.screen()));
    driver.click(cx, cy);

    let after_chip = driver.screen();
    assert!(
        after_chip.contains("CREATE INDEX CONCURRENTLY idx_orders_user_id ON orders (user_id);"),
        "the chip's own full, exact SQL (not a fragment parsed out of its \
         label or popover body) must land in the editor:\n{after_chip}"
    );
    assert!(
        after_chip.contains("Inserted into query tab"),
        "a toast should confirm the SQL was inserted into the active query tab:\n{after_chip}"
    );
}

/// Sidebar list/grid toggle: the two icon buttons above the Explorer
/// panel's connections switch between the tree and a card-grid of the
/// same two mock connections — matching the Electron reference's own
/// `sidebar.ts` list/grid toggle. Clicking a grid card selects that
/// connection, same as the tree row it mirrors.
///
/// The card's full "name — type · N tables · SSL state" text
/// (`DbClientApp::connections_grid_items`) only asserts on the name
/// prefix here: `IconGrid::paint_cells`'s own "TUI story" caps every
/// tile at one label row with no wrap, so at this sidebar's real column
/// width the longer connections truncate well before the type/stat
/// half — a real, backend-specific primitive limit (see
/// `connections_tile_size`'s own doc), not something this test papers
/// over with a wider driver than the shipped chrome actually gets. The
/// full card content is confirmed visually instead, on a GUI backend
/// where the two-line wrap applies, by `macos_db_client_capture.rs`.
#[test]
fn db_client_app_sidebar_connections_grid_toggle() {
    let app = DbClientApp::new();
    let config = app.config();
    let mut driver = driver_with_shell(app, config, 120, 40);

    let initial = driver.screen();
    assert!(
        initial.contains("orders") && initial.contains("products"),
        "the tree view should show the active connection's tables:\n{initial}"
    );

    // The button is icon-only (quadraui#3430) -- `"table"`'s own TUI
    // ASCII fallback is a single "G", painted inside its own bracket
    // pair ("[ G") distinctly from the List button's "[ L" right next
    // to it, so this searches for the bracketed glyph rather than a
    // label that no longer paints.
    let (x, y) = driver.find("[ G").unwrap_or_else(|| {
        panic!(
            "the Grid view-toggle button should paint:\n{}",
            driver.screen()
        )
    });
    driver.click(x, y);

    let grid = driver.screen();
    assert!(
        !grid.contains("orders"),
        "switching to grid view should stop painting the tree's own table \
         rows:\n{grid}"
    );
    assert!(
        grid.contains("Local Postgres") && grid.contains("Analytics"),
        "both mock connections should show as cards:\n{grid}"
    );

    // Clicking a card selects that connection — same as clicking it in
    // the tree — confirmed by the status bar's active-connection segment
    // (which carries the connection's full, untruncated name, unlike the
    // grid card itself).
    assert!(
        grid.contains(" Local Postgres "),
        "Local Postgres should start as the active connection in the \
         status bar:\n{grid}"
    );
    let (cx, cy) = driver.find("Analytics").unwrap_or_else(|| {
        panic!(
            "the Analytics card should be clickable:\n{}",
            driver.screen()
        )
    });
    driver.click(cx, cy);
    let after_select = driver.screen();
    assert!(
        after_select.contains(" Analytics (read-only) "),
        "clicking the Analytics card should make it the active \
         connection in the status bar:\n{after_select}"
    );

    // Toggle back to the list view -- same icon-only bracket search as
    // the Grid button above ("list-unordered"'s own ASCII fallback is
    // "L").
    let (lx, ly) = driver.find("[ L").unwrap_or_else(|| {
        panic!(
            "the List view-toggle button should paint:\n{}",
            driver.screen()
        )
    });
    driver.click(lx, ly);
    let back_to_tree = driver.screen();
    assert!(
        back_to_tree.contains("orders") && back_to_tree.contains("events"),
        "switching back to list view should paint the tree's rows again:\n{back_to_tree}"
    );
}

/// Ctrl+K's "New Query (multi-statement)" opens a tab showing a 2-3
/// statement mock query in a read-only header strip over 2-3
/// independently-resizable result-set tables — matching the Electron
/// reference's own `MultiQueryView`.
#[test]
fn db_client_app_multiquery_tab_shows_three_resizable_result_sets() {
    let app = DbClientApp::new();
    let config = app.config();
    let mut driver = driver_with_shell(app, config, 120, 40);

    driver.ctrl_char('k');
    let (x, y) = driver
        .find("New Query (multi-statement)")
        .unwrap_or_else(|| {
            panic!(
                "palette should list the multi-statement query action:\n{}",
                driver.screen()
            )
        });
    driver.click(x, y);
    driver.press_named(NamedKey::Enter);

    let screen = driver.screen();
    assert!(
        screen.contains("Multi-statement Query"),
        "the tab strip should show the opened tab:\n{screen}"
    );
    assert!(
        screen.contains("SELECT id, name, email FROM users LIMIT 3")
            && screen.contains("SELECT sku, name, price_cents FROM products"),
        "the SQL header strip should show the tab's own statements:\n{screen}"
    );
    assert!(
        screen.contains("Result Set 1 — users")
            && screen.contains("Result Set 2 — orders")
            && screen.contains("Result Set 3 — products"),
        "every pane's own header should paint:\n{screen}"
    );
    assert!(
        screen.contains("Ada Lovelace"),
        "the first pane's own mock rows should paint through a real \
         DataTable:\n{screen}"
    );
    assert!(
        screen.contains("Keyboard"),
        "the third pane's own mock rows should paint:\n{screen}"
    );
    assert!(
        !screen.contains("Auto-run"),
        "the query toolbar should not paint for this tab kind:\n{screen}"
    );

    // Drag the outer `SplitTree` divider down — just above the second
    // pane's own header, within `MULTIQUERY_DIVIDER_TOLERANCE` — and
    // confirm the panes actually resized: the second pane's header
    // should have moved further down the screen.
    let (div_x, pane2_y_before) = driver
        .find("Result Set 2")
        .expect("second pane header should paint");
    let divider_y = pane2_y_before - 1.0;
    driver.drag(div_x, divider_y, div_x, divider_y + 4.0);

    let (_, pane2_y_after) = driver
        .find("Result Set 2")
        .expect("second pane header should still paint after the drag");
    assert!(
        pane2_y_after > pane2_y_before,
        "dragging the outer divider down should grow the first pane and \
         push the second pane's header further down the screen: \
         before={pane2_y_before}, after={pane2_y_after}"
    );
}

/// Ctrl+K's "Open Performance tab" opens a bar chart of mock
/// query-timing history; "Run benchmark" simulates a new run (a brief
/// `Spinner` state, driven by the same tick mechanism as the AI panel's
/// reply delay) and appends a new bar — matching the Electron
/// reference's own `PerformanceView`.
#[test]
fn db_client_app_performance_tab_run_benchmark_appends_a_bar() {
    let app = DbClientApp::new();
    let config = app.config();
    let mut driver = driver_with_shell(app, config, 120, 40);

    driver.ctrl_char('k');
    let (x, y) = driver.find("Open Performance tab").unwrap_or_else(|| {
        panic!(
            "palette should list the Open Performance tab action:\n{}",
            driver.screen()
        )
    });
    driver.click(x, y);
    driver.press_named(NamedKey::Enter);

    let screen = driver.screen();
    assert!(
        screen.contains("Performance"),
        "the tab strip should show the opened tab:\n{screen}"
    );
    assert!(
        screen.contains("Run benchmark"),
        "the run button should paint:\n{screen}"
    );
    assert!(
        screen.contains("8 runs") && screen.contains("avg 57ms") && screen.contains("last 55ms"),
        "the summary line should report the seeded run history \
         (8 runs, Electron reference's own mock/performance.ts values):\n{screen}"
    );
    assert!(
        !screen.contains("Auto-run"),
        "the query toolbar should not paint for this tab kind:\n{screen}"
    );

    let (bx, by) = driver
        .find("Run benchmark")
        .expect("the run button should be clickable");
    let reaction = driver.click(bx, by);
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "clicking Run benchmark must redraw"
    );
    let running = driver.screen();
    assert!(
        running.contains("Running..."),
        "the button should swap to its running label while the \
         simulated run is pending:\n{running}"
    );

    // Advance the simulated run delay to completion.
    for _ in 0..7 {
        driver.tick();
    }

    let done = driver.screen();
    assert!(
        done.contains("Run benchmark"),
        "the button should restore its idle label once the run completes:\n{done}"
    );
    assert!(
        done.contains("9 runs") && done.contains("avg 55ms") && done.contains("last 40ms"),
        "completing the run should append a new, deterministically-mocked \
         bar and update the summary:\n{done}"
    );
}

/// Dragging a results-table column divider widens/narrows the dragged
/// column and reciprocally resizes the table's last column, per
/// `DataTable::drag_divider`'s own documented contract — every column
/// between the two (here, `id` and `email`) keeps its own resolved
/// width exactly, only shifting position as columns to their left
/// change width.
///
/// Column widths aren't exposed by `DbClientApp` (and `driver.app()`
/// on a `driver_with_shell` driver only reaches the opaque
/// `ShellAdapter`, not the app's own inherent methods), so this reads
/// widths purely from the rendered screen: consecutive header labels
/// (`ID`, `NAME`, `EMAIL`, `CREATED_AT` — uppercase, matching the
/// Electron reference's own header styling) share the same
/// `cell_padding_x` inset into their own column, so the gap between any
/// two consecutive labels' `find()` x-positions is exactly that left
/// column's resolved width, with the inset canceling out. No coordinate
/// is ever hardcoded — every position comes from `find()`.
#[test]
fn dragging_a_results_table_divider_resizes_only_that_column() {
    let app = DbClientApp::new();
    let config = app.config();
    let mut driver = driver_with_shell(app, config, 120, 40);

    let (_, header_y) = driver.find("NAME").expect("NAME header should paint");
    let id_x_before = driver.find("ID").expect("ID header should paint").0;
    let name_x_before = driver.find("NAME").expect("NAME header should paint").0;
    let email_x_before = driver.find("EMAIL").expect("EMAIL header should paint").0;
    let created_x_before = driver
        .find("CREATED_AT")
        .expect("CREATED_AT header should paint")
        .0;
    let id_w_before = name_x_before - id_x_before;
    let name_w_before = email_x_before - name_x_before;
    let email_w_before = created_x_before - email_x_before;

    // `EMAIL`'s column starts one cell before its padded label text, and
    // the `│` separator between `NAME` and `EMAIL` is `NAME`'s own last
    // cell, one further left — the single cell the TUI divider grab zone
    // claims.
    let divider_x = email_x_before - 2.0;

    // Widen by 3 cells — clear of the 4.0-cell resize floor for a
    // 120-column layout, where each of the 4 equal-share columns starts
    // out well above it.
    driver.drag(divider_x, header_y, divider_x + 3.0, header_y);

    let id_x_after = driver.find("ID").expect("ID header should paint").0;
    let name_x_after = driver.find("NAME").expect("NAME header should paint").0;
    let email_x_after = driver.find("EMAIL").expect("EMAIL header should paint").0;
    let created_x_after = driver
        .find("CREATED_AT")
        .expect("CREATED_AT header should still paint")
        .0;
    let id_w_after = name_x_after - id_x_after;
    let name_w_after = email_x_after - name_x_after;
    let email_w_after = created_x_after - email_x_after;

    assert!(
        name_w_after > name_w_before,
        "dragging the divider right should widen `name`: before={name_w_before}, after={name_w_after}"
    );
    assert_eq!(
        id_w_after, id_w_before,
        "id must keep its own resolved width — it doesn't border the \
         dragged divider: before={id_w_before}, after={id_w_after}"
    );
    // Measured as a gap between two `find()` labels, `email`'s width
    // carries up to 1 cell of rounding noise from `name`'s now-different
    // (real, float) resolved width cascading into where the cell grid
    // rounds email's own start — not a sign email's *own* override
    // moved, which `id`'s rounding-immune exact check above already
    // rules out for the rest of the row.
    assert!(
        (email_w_after - email_w_before).abs() <= 1.0,
        "email must keep its own resolved width (within rounding) even \
         though `name` widening shifts its position right: \
         before={email_w_before}, after={email_w_after}"
    );
    // `created_at` (the last column, which `find` above already proved
    // still painted — not dropped off an overflowing viewport) must
    // shift right by roughly the amount `name` grew, following `email`'s
    // own unchanged width — this holds regardless of whether
    // `created_at`'s own width shrank to reciprocally absorb the slack
    // (`drag_divider`'s real contract), since a label-gap measurement
    // only sees position, not `created_at`'s own trailing edge.
    let name_growth = name_w_after - name_w_before;
    let created_shift = created_x_after - created_x_before;
    assert!(
        (created_shift - name_growth).abs() <= 1.0,
        "created_at's label should shift right by roughly `name`'s \
         growth: before={created_x_before}, after={created_x_after}, \
         name_growth={name_growth}, created_shift={created_shift}"
    );
}

/// Dragging the "New Query" tab past "users" reorders the strip —
/// `TabBar`'s own built-in press-drag-release gesture now round-trips
/// through `Workspace::map_tab_event`'s `TabBarEvent::TabReordered` arm
/// (previously dropped on the floor) to `WorkspaceEvent::Reordered`,
/// which this app's existing, fully generic `self.workspace.apply(intent)`
/// in its `UiEvent::Workspace` arm already knew how to carry out. No
/// `DbClientApp` code changed for this to work.
#[test]
fn dragging_a_query_tab_reorders_the_strip() {
    let app = DbClientApp::new();
    let config = app.config();
    let mut driver = driver_with_shell(app, config, 120, 40);

    driver.ctrl_char('t');
    let initial = driver.screen();
    let new_query_before = initial
        .find("New Query")
        .expect("tab strip shows New Query");
    let users_before = initial
        .find("users×")
        .expect("tab strip shows the users tab");
    assert!(
        users_before < new_query_before,
        "users must start before the New Query tab:\n{initial}"
    );

    let (x0, y0) = driver.find("users×").unwrap();
    let (x1, y1) = driver.find("New Query").unwrap();
    driver.mouse_down(x0, y0);
    // Past the drag threshold and landing on the New Query tab's body.
    driver.mouse_move(x1 + 3.0, y1);
    driver.mouse_up(x1 + 3.0, y1);

    let after = driver.screen();
    let new_query_after = after
        .find("New Query")
        .expect("tab strip still shows New Query");
    let users_after = after
        .find("users×")
        .expect("tab strip still shows the users tab");
    assert!(
        new_query_after < users_after,
        "dragging users past New Query must reorder the strip so New \
         Query now paints first:\n{after}"
    );
}

/// Coordinates of the center of the *last* (bottommost) row containing
/// `needle`, in the same `(x + 0.5, y + 0.5)` cell-center convention
/// `TuiDriver::find`'s own doc describes — needed where `find`'s
/// "first row" rule would land on an earlier, unrelated match (e.g. the
/// export wizard's "Export results" title painting above its own
/// "Export" button).
fn find_last(screen: &str, needle: &str) -> Option<(f32, f32)> {
    let (row, col) = screen
        .lines()
        .enumerate()
        .filter_map(|(y, line)| line.rfind(needle).map(|x| (y, x)))
        .last()?;
    Some((col as f32 + 0.5, row as f32 + 0.5))
}

/// Drives the export wizard end-to-end through all three steps: Ctrl+K's
/// "Export results..." opens it on the active query tab's results
/// (seeded by `DbClientApp::new`'s own `open_table("users", true)`),
/// Next advances to the destination step where a real `Browse...`
/// button opens a real `FolderPicker` (dismissed with Escape, which
/// closes only the picker, not the whole wizard), Export starts the
/// simulated run, and ticking it to completion closes the wizard and
/// shows the success toast — matching the Electron reference's own
/// `ExportWizard`/`finishExportWizard` round trip.
#[test]
fn db_client_app_export_wizard_full_round_trip() {
    let app = DbClientApp::new();
    let config = app.config();
    let mut driver = driver_with_shell(app, config, 120, 40);

    // ── Step 1: Format ──────────────────────────────────────────────────
    driver.ctrl_char('k');
    let (x, y) = driver.find("Export results...").unwrap_or_else(|| {
        panic!(
            "palette should list Export results...:\n{}",
            driver.screen()
        )
    });
    driver.click(x, y);
    driver.press_named(NamedKey::Enter);

    let step1 = driver.screen();
    assert!(
        step1.contains("Export results"),
        "the wizard's modal title should paint:\n{step1}"
    );
    assert!(
        step1.contains("Export") && step1.contains("rows from \"users\""),
        "step 1's hint should name the active table's row count:\n{step1}"
    );
    assert!(
        step1.contains("CSV"),
        "the real Select should show its first option, CSV:\n{step1}"
    );
    assert!(
        step1.contains("Next") && step1.contains("Cancel"),
        "step 1 should show Cancel/Next buttons:\n{step1}"
    );

    // ── Step 2: Destination ─────────────────────────────────────────────
    let (nx, ny) = driver.find("Next").expect("Next button should paint");
    driver.click(nx, ny);

    let step2 = driver.screen();
    assert!(
        step2.contains("Destination:"),
        "step 2's hint should preview the destination path:\n{step2}"
    );
    assert!(
        step2.contains("Browse..."),
        "step 2 should show the real Browse... button:\n{step2}"
    );
    assert!(
        step2.contains("Include column headers") && step2.contains("Overwrite if exists"),
        "step 2 should show the two real checkboxes (Form Toggle fields):\n{step2}"
    );
    assert!(
        step2.contains("Back") && step2.contains("Export"),
        "step 2 should show Back/Export buttons:\n{step2}"
    );

    // Browse... opens a real FolderPicker over the real filesystem.
    let (bx, by) = driver
        .find("Browse...")
        .expect("Browse... button should be clickable");
    driver.click(bx, by);
    let browsing = driver.screen();
    assert!(
        browsing.contains("Open Folder"),
        "clicking Browse... should open a real FolderPicker:\n{browsing}"
    );

    // Escape dismisses only the picker, not the whole wizard.
    driver.press_named(NamedKey::Escape);
    let after_escape = driver.screen();
    assert!(
        after_escape.contains("Destination:") && after_escape.contains("Browse..."),
        "Escape should close only the folder picker, leaving step 2 open:\n{after_escape}"
    );

    // ── Step 3: Progress + completion ───────────────────────────────────
    // `find("Export")` would land on the dialog's own "Export results"
    // title (the first, topmost match) rather than the step-2 "Export"
    // button below it, so this locates the *last* row containing
    // "Export" instead — the button row, since it paints below the
    // title.
    let (ex, ey) = find_last(&driver.screen(), "Export").expect("Export button should paint");
    let reaction = driver.click(ex, ey);
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "clicking Export must redraw into step 3"
    );
    let running = driver.screen();
    assert!(
        running.contains("Exporting..."),
        "step 3 should show the real ProgressBar's in-progress label:\n{running}"
    );
    assert!(
        running.contains("Rows:"),
        "step 3's summary should list the row count:\n{running}"
    );

    for _ in 0..5 {
        driver.tick();
    }

    let done = driver.screen();
    assert!(
        !done.contains("Export results"),
        "the wizard should close once the simulated run completes:\n{done}"
    );
    assert!(
        done.contains("Exported") && done.contains("to users.csv"),
        "completing the run should show the success toast naming the \
         exported file:\n{done}"
    );
}

/// Trying to export while the active tab isn't a query tab (the same
/// first condition the Electron reference's own `openExportWizard`
/// guard checks: `tab.kind !== "query"`) shows the guard toast instead
/// of opening an empty wizard — `results_rows`/`active_table` are
/// shared app state, not per-tab (see this module's own doc on query
/// tabs sharing one field set), so the ER diagram tab is the reachable
/// way to make `active_query_tab_has_results` false.
#[test]
fn db_client_app_export_wizard_guards_non_query_tab() {
    let app = DbClientApp::new();
    let config = app.config();
    let mut driver = driver_with_shell(app, config, 120, 40);

    driver.ctrl_char('k');
    let (x, y) = driver
        .find("Open ER diagram")
        .expect("palette should list Open ER diagram");
    driver.click(x, y);
    driver.press_named(NamedKey::Enter);
    assert!(
        driver.screen().contains("ER Diagram") || driver.screen().contains("er:diagram"),
        "the ER diagram tab should now be active:\n{}",
        driver.screen()
    );

    driver.ctrl_char('k');
    let (x, y) = driver
        .find("Export results...")
        .expect("palette should list Export results...");
    driver.click(x, y);
    driver.press_named(NamedKey::Enter);

    let screen = driver.screen();
    assert!(
        !screen.contains("Export results"),
        "the wizard must not open while a non-query tab is active:\n{screen}"
    );
    assert!(
        screen.contains("Run a query with results first"),
        "an info toast should explain why:\n{screen}"
    );
}

/// Drives the bottom panel's Terminal tab: switching to it shows the
/// scripted `psql` welcome banner, a click inside it grabs real routing
/// focus on the `Terminal` widget (per that primitive's own "a left
/// press... takes focus" contract), and typing `\dt` + Enter echoes the
/// command and appends the canned relation listing — a direct port of
/// the Electron reference's own mock `Terminal`/`fakeResponseFor`.
#[test]
fn db_client_app_terminal_tab_echoes_command() {
    let app = DbClientApp::new();
    let config = app.config();
    let mut driver = driver_with_shell(app, config, 120, 40);

    let (tx, ty) = driver
        .find("TERMINAL")
        .expect("the bottom panel's TERMINAL tab should paint");
    driver.click(tx, ty);

    let opened = driver.screen();
    assert!(
        opened.contains("psql (14.9"),
        "switching to the Terminal tab should show the scripted psql \
         welcome banner:\n{opened}"
    );
    assert!(
        opened.contains("psql=#"),
        "the live input row should show the psql prompt:\n{opened}"
    );

    // Click inside the terminal content area to give the real `Terminal`
    // widget routing focus, the same way a real click would.
    let (px, py) = driver
        .find("psql (14.9")
        .expect("the welcome banner row should be clickable");
    driver.click(px, py);

    for c in "\\dt".chars() {
        driver.type_char(c);
    }
    let typed = driver.screen();
    assert!(
        typed.contains("psql=# \\dt"),
        "typed input should echo on the live input line:\n{typed}"
    );

    driver.press_named(NamedKey::Enter);
    let after_enter = driver.screen();
    assert!(
        after_enter.contains("List of relations") && after_enter.contains("users"),
        "Enter should submit \\dt and append the canned relation listing:\n{after_enter}"
    );
}

#[test]
fn editor_widget_runs_a_substitution_through_the_colon_command_line() {
    let mut driver = editor_driver();
    focus_editor(&mut driver);
    driver.type_char(':');
    // The status line below the editor shows the command line itself,
    // live, as it's typed — the built-in prompt's "mode indicator".
    assert!(driver.screen_contains(":"), "{}", driver.screen());
    // `%` so the substitution runs whole-file, regardless of which line
    // the click in `focus_editor` happened to land the cursor on.
    for c in "%s/hello/goodbye/".chars() {
        driver.type_char(c);
    }
    assert!(
        driver.screen_contains(":%s/hello/goodbye/"),
        "{}",
        driver.screen()
    );
    driver.press_named(NamedKey::Enter);
    assert!(
        driver.app().editor.text().contains("goodbye"),
        "{}",
        driver.app().editor.text()
    );
    assert!(
        !driver.screen_contains(":s/"),
        "the prompt should have closed"
    );
    assert!(driver.screen_contains("goodbye"), "{}", driver.screen());
}

#[test]
fn editor_widget_searches_with_incremental_highlight_and_n_repeats() {
    let mut driver = editor_driver();
    focus_editor(&mut driver);
    driver.type_char('/');
    assert!(driver.screen_contains("/"), "{}", driver.screen());
    for c in "greeting".chars() {
        driver.type_char(c);
    }
    // Incremental highlight: the match is styled differently from plain
    // text while the search prompt is still open, before Enter.
    let hit = driver.find_bounds("greeting").expect("match painted");
    let plain = driver.find_bounds("fn main").expect("unrelated line");
    let highlighted = driver
        .style_at(hit.x as u16 + 1, hit.y as u16)
        .expect("styled cell");
    let unhighlighted = driver
        .style_at(plain.x as u16, plain.y as u16)
        .expect("styled cell");
    assert_ne!(highlighted.bg, unhighlighted.bg, "{}", driver.screen());

    driver.press_named(NamedKey::Enter);
    assert!(!driver.screen_contains("/greeting"), "prompt should close");
    let sel = *driver.app().editor.selections().expect("view").primary();
    // "greeting" appears twice in the sample (`let greeting = …` and the
    // `{greeting}` interpolation) — the first forward match from (0, 0)
    // is the one on line 1.
    assert_eq!(sel.head, quadraui_text::Pos::new(1, 8), "{sel:?}");

    // `n` repeats the search forward, landing on the second occurrence.
    driver.type_char('n');
    let sel = *driver.app().editor.selections().expect("view").primary();
    assert_eq!(sel.head, quadraui_text::Pos::new(2, 15), "{sel:?}");

    // `n` again wraps back around to the first.
    driver.type_char('n');
    let sel = *driver.app().editor.selections().expect("view").primary();
    assert_eq!(sel.head, quadraui_text::Pos::new(1, 8), "{sel:?}");
}

/// `za` on `fn main() {` folds the indented block under it with no fold
/// defined first (the range the document detects there), hiding both
/// body lines, and `za` again shows them.
#[test]
fn editor_widget_za_hides_and_shows_an_indented_block() {
    let mut driver = editor_driver();
    focus_editor(&mut driver);
    driver.type_char('z');
    driver.type_char('a');
    assert!(
        !driver.screen_contains("let greeting"),
        "{}",
        driver.screen()
    );
    assert!(!driver.screen_contains("println!"), "{}", driver.screen());
    assert!(driver.screen_contains("fn main"), "{}", driver.screen());

    driver.type_char('z');
    driver.type_char('a');
    assert!(
        driver.screen_contains("let greeting"),
        "{}",
        driver.screen()
    );
    assert!(driver.screen_contains("println!"), "{}", driver.screen());
}

/// `zfj` from the `let greeting` line folds it together with the
/// `println!` line below, hiding the latter; `za` toggles that same
/// manually defined fold open and closed again.
#[test]
fn editor_widget_zfj_then_za_toggles_a_manual_fold() {
    let mut driver = editor_driver();
    focus_editor(&mut driver);
    driver.type_char('j');
    driver.type_char('z');
    driver.type_char('f');
    driver.type_char('j');
    assert!(!driver.screen_contains("println!"), "{}", driver.screen());
    assert!(
        driver.screen_contains("let greeting"),
        "{}",
        driver.screen()
    );

    driver.type_char('z');
    driver.type_char('a');
    assert!(driver.screen_contains("println!"), "{}", driver.screen());

    driver.type_char('z');
    driver.type_char('a');
    assert!(!driver.screen_contains("println!"), "{}", driver.screen());
}

/// VS Code's `Ctrl+Shift+[` with the cursor inside `main`'s body folds
/// that indented block with no fold defined first, and `Down` afterwards
/// leaves it folded instead of reopening it.
#[test]
fn editor_widget_vscode_ctrl_shift_bracket_folds_the_block_and_down_keeps_it_folded() {
    let mut driver = TuiDriver::new(
        quadraui::app::Run::new(editor_widget_ex::EditorDemo::with_startup_keymap("vscode")),
        60,
        12,
    );
    focus_editor(&mut driver);
    driver.press_named(NamedKey::Down);
    driver.dispatch(UiEvent::KeyPressed {
        key: Key::Char('['),
        modifiers: Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        },
        repeat: false,
    });
    assert!(
        !driver.screen_contains("let greeting"),
        "{}",
        driver.screen()
    );
    assert!(!driver.screen_contains("println!"), "{}", driver.screen());
    assert!(driver.screen_contains("fn main"), "{}", driver.screen());

    driver.press_named(NamedKey::Down);
    assert!(
        !driver.screen_contains("let greeting"),
        "{}",
        driver.screen()
    );
    assert!(!driver.screen_contains("println!"), "{}", driver.screen());
}

/// On a US keyboard layout, a GTK host derives [`Key::Char`] from the
/// shifted keyval, so `Ctrl+Shift+[`/`Ctrl+Shift+]` arrive as `{`/`}`
/// rather than `[`/`]`. The VS Code fold/unfold chord accepts both forms.
#[test]
fn editor_widget_vscode_ctrl_shift_brace_folds_and_unfolds_the_block() {
    let mut driver = TuiDriver::new(
        quadraui::app::Run::new(editor_widget_ex::EditorDemo::with_startup_keymap("vscode")),
        60,
        12,
    );
    focus_editor(&mut driver);
    driver.press_named(NamedKey::Down);
    driver.dispatch(UiEvent::KeyPressed {
        key: Key::Char('{'),
        modifiers: Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        },
        repeat: false,
    });
    assert!(
        !driver.screen_contains("let greeting"),
        "{}",
        driver.screen()
    );
    assert!(!driver.screen_contains("println!"), "{}", driver.screen());
    assert!(driver.screen_contains("fn main"), "{}", driver.screen());

    driver.dispatch(UiEvent::KeyPressed {
        key: Key::Char('}'),
        modifiers: Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        },
        repeat: false,
    });
    assert!(
        driver.screen_contains("let greeting"),
        "{}",
        driver.screen()
    );
    assert!(driver.screen_contains("println!"), "{}", driver.screen());
}

/// `zM` closes every fold on the view, even one `zo` left open; `zR`
/// opens every one of them back up — Vim's own "close/open the lot"
/// regardless of which `z` command defined or opened each one.
#[test]
fn editor_widget_zm_then_zr_closes_and_opens_every_fold() {
    let mut driver = editor_driver();
    focus_editor(&mut driver);
    driver.type_char('j');
    driver.type_char('z');
    driver.type_char('f');
    driver.type_char('j');
    driver.type_char('z');
    driver.type_char('o');
    assert!(driver.screen_contains("println!"), "{}", driver.screen());

    driver.type_char('z');
    driver.type_char('M');
    assert!(!driver.screen_contains("println!"), "{}", driver.screen());

    driver.type_char('z');
    driver.type_char('R');
    assert!(driver.screen_contains("println!"), "{}", driver.screen());
}

/// A `/` search match landing on a line hidden inside a closed fold
/// opens that fold immediately, the same way a real jump or mark would
/// — the cursor never lands on a line the view isn't drawing.
#[test]
fn editor_widget_search_into_a_closed_fold_opens_it() {
    let mut driver = editor_driver();
    focus_editor(&mut driver);
    driver.type_char('j');
    driver.type_char('z');
    driver.type_char('f');
    driver.type_char('j');
    assert!(!driver.screen_contains("println!"), "{}", driver.screen());

    driver.type_char('/');
    for c in "println".chars() {
        driver.type_char(c);
    }
    driver.press_named(NamedKey::Enter);

    assert!(
        driver.screen_contains("println!"),
        "a match inside a closed fold should open it: {}",
        driver.screen()
    );
    let sel = *driver.app().editor.selections().expect("view").primary();
    assert_eq!(sel.head.line, 2, "{sel:?}");
}

#[test]
fn editor_widget_shows_the_search_prompt_while_typed_in_visual_mode() {
    let mut driver = editor_driver();
    focus_editor(&mut driver);
    driver.type_char('v');
    assert!(
        driver.screen_contains("-- Visual --"),
        "{}",
        driver.screen()
    );
    driver.type_char('/');
    // The same built-in prompt line Normal mode shows must paint here
    // too, live, while the pattern is typed.
    assert!(driver.screen_contains("/"), "{}", driver.screen());
    for c in "greeting".chars() {
        driver.type_char(c);
    }
    assert!(driver.screen_contains("/greeting"), "{}", driver.screen());

    driver.press_named(NamedKey::Enter);
    assert!(!driver.screen_contains("/greeting"), "prompt should close");
    // Submitting from Visual mode stays in Visual, extending the
    // selection to the match rather than leaving it the way `:` does.
    assert!(
        driver.screen_contains("-- Visual --"),
        "{}",
        driver.screen()
    );
    let sel = *driver.app().editor.selections().expect("view").primary();
    assert_eq!(sel.anchor, quadraui_text::Pos::new(0, 0));
    assert_eq!(sel.head, quadraui_text::Pos::new(1, 8), "{sel:?}");
}

// ─── SyntaxDemo: `EditorWidget::with_language` over quadraui-syntax ────────

#[cfg(feature = "syntax")]
fn syntax_driver() -> TuiDriver<quadraui::app::Run<tui_editor_syntax_ex::SyntaxDemo>> {
    TuiDriver::new(
        quadraui::app::Run::new(tui_editor_syntax_ex::SyntaxDemo::new()),
        60,
        16,
    )
}

/// `fn` (a keyword) and the `"hello"` string literal (minus its quotes,
/// which `find` would also match as part of the surrounding text) each
/// paint in a distinct colour, both mapped from `Theme::default()` — the
/// same palette [`tui_editor_syntax_ex::SyntaxDemo::new`] leaves in place
/// (no `with_theme` call) — through `EditorWidget::with_language`, not a
/// literal colour the example chose itself.
#[cfg(feature = "syntax")]
#[test]
fn editor_syntax_colours_rust_keywords_and_strings_through_the_theme() {
    let driver = syntax_driver();
    let screen = driver.screen();
    assert!(driver.screen_contains("fn main"), "{screen}");
    assert!(driver.screen_contains("\"hello\""), "{screen}");

    let theme = quadraui::Theme::default();
    let keyword_fg = quadraui::tui::ratatui_color(theme.accent_fg);
    let string_fg = quadraui::tui::ratatui_color(theme.match_fg);

    // `+1`: the document's own default cursor sits on `fn`'s first
    // column before anything focuses the editor, and a cursor cell
    // paints inverted, not its span's own colour — `fn`'s second column
    // is still inside the same keyword span (bytes 0..2) but outside the
    // cursor cell.
    let fn_cell = driver.find_bounds("fn main").expect("`fn` painted");
    let fn_style = driver
        .style_at(fn_cell.x as u16 + 1, fn_cell.y as u16)
        .expect("styled cell");
    assert_eq!(
        fn_style.fg, keyword_fg,
        "`fn` should be the keyword colour:\n{screen}"
    );

    let hello_cell = driver.find_bounds("hello").expect("string literal painted");
    let hello_style = driver
        .style_at(hello_cell.x as u16, hello_cell.y as u16)
        .expect("styled cell");
    assert_eq!(
        hello_style.fg, string_fg,
        "the string literal should be the string colour:\n{screen}"
    );

    // `greeting`'s first occurrence (the `let` binding's own name) isn't
    // any capture the Rust query names — plain text, neither colour.
    let plain_cell = driver.find_bounds("greeting").expect("identifier painted");
    let plain_style = driver
        .style_at(plain_cell.x as u16, plain_cell.y as u16)
        .expect("styled cell");
    assert_ne!(plain_style.fg, keyword_fg, "{screen}");
    assert_ne!(plain_style.fg, string_fg, "{screen}");
}

/// The SQL session gets its own grammar: `SELECT`/`FROM`/`WHERE` are
/// keywords, `'active'` is a string literal — same two colours as the
/// Rust session above, proving the mapping is generic across languages,
/// not hand-tuned per grammar.
#[cfg(feature = "syntax")]
#[test]
fn editor_syntax_colours_sql_keywords_and_strings_through_the_theme() {
    let driver = syntax_driver();
    let screen = driver.screen();
    assert!(driver.screen_contains("SELECT name"), "{screen}");
    assert!(driver.screen_contains("'active'"), "{screen}");

    let theme = quadraui::Theme::default();
    let keyword_fg = quadraui::tui::ratatui_color(theme.accent_fg);
    let string_fg = quadraui::tui::ratatui_color(theme.match_fg);

    // `+1`: see the matching comment on the Rust test above — this
    // session's own default cursor sits on `SELECT`'s first column.
    let select_cell = driver.find_bounds("SELECT").expect("`SELECT` painted");
    let select_style = driver
        .style_at(select_cell.x as u16 + 1, select_cell.y as u16)
        .expect("styled cell");
    assert_eq!(select_style.fg, keyword_fg, "{screen}");

    let active_cell = driver
        .find_bounds("active")
        .expect("string literal painted");
    let active_style = driver
        .style_at(active_cell.x as u16, active_cell.y as u16)
        .expect("styled cell");
    assert_eq!(active_style.fg, string_fg, "{screen}");
}

/// Typing into the Rust session then undoing restores not just the text
/// but the painted highlight — `quadraui-editor` keeps the attached
/// `Syntax` in sync on every edit, undo included.
#[cfg(feature = "syntax")]
#[test]
fn editor_syntax_stays_correct_after_typing_and_undo() {
    let mut driver = syntax_driver();
    let (x, y) = driver.find("fn main").expect("rust session painted");
    driver.click(x, y);

    let theme = quadraui::Theme::default();
    let keyword_fg = quadraui::tui::ratatui_color(theme.accent_fg);

    for c in "ifn ".chars() {
        driver.type_char(c);
    }
    driver.press_named(NamedKey::Escape);
    assert!(
        driver.screen_contains("fn fn main"),
        "typed text landed:\n{}",
        driver.screen()
    );

    driver.type_char('u');
    assert!(
        !driver.screen_contains("fn fn main"),
        "undo removed the typed text:\n{}",
        driver.screen()
    );
    let fn_cell = driver.find_bounds("fn main").expect("`fn` painted again");
    // `+1`: Vim's undo puts the cursor at the start of the undone change,
    // i.e. on `fn`'s first column, so sample the `n` beside it instead.
    let fn_style = driver
        .style_at(fn_cell.x as u16 + 1, fn_cell.y as u16)
        .expect("styled cell");
    assert_eq!(
        fn_style.fg,
        keyword_fg,
        "undo must restore the keyword highlight, not just the text:\n{}",
        driver.screen()
    );
}

/// The Rust sample's `fn main() { … }` body is one indent-derived fold:
/// its header row's gutter shows a trailing `-` (open but foldable), one
/// cell left of where the line's own text starts. A click there closes
/// it — the header stays, its body leaves the screen, and the marker
/// flips to `+` — the same state `za` on the header would leave; a
/// second click on the same cell reopens it.
#[cfg(feature = "syntax")]
#[test]
fn gutter_fold_marker_click_closes_and_reopens_the_rust_sample_body() {
    let mut driver = syntax_driver();
    // Two clicks on the same cell in this test's own back-to-back calls
    // would otherwise fold into one `DoubleClick` under
    // `TuiBackend`'s real 400ms detector — this test means two separate
    // presses, not a double-click.
    driver.set_double_click_folding(false);
    assert!(
        driver.screen_contains("let greeting"),
        "the body starts visible:\n{}",
        driver.screen()
    );
    let (header_x, header_y) = driver.find("fn main").expect("rust header painted");
    let marker_x = header_x - 1.0;
    // The header's own line number is `1`, right before the marker.
    assert!(
        driver.find_bounds("1-").is_some(),
        "line 1's gutter shows an open fold marker:\n{}",
        driver.screen()
    );

    // `click` only delivers `MouseDown`, and a left press on the gutter
    // also starts a text drag (any non-`Empty` hit does) — a matching
    // `mouse_up` is needed before the *next* press lands as a fresh one
    // rather than a continuation of the still-captured one from this click.
    driver.mouse_down(marker_x, header_y);
    driver.mouse_up(marker_x, header_y);
    assert!(
        !driver.screen_contains("let greeting"),
        "closing the fold hides its body:\n{}",
        driver.screen()
    );
    assert!(
        driver.find_bounds("1+").is_some(),
        "the marker flips to closed:\n{}",
        driver.screen()
    );

    driver.mouse_down(marker_x, header_y);
    driver.mouse_up(marker_x, header_y);
    assert!(
        driver.screen_contains("let greeting"),
        "a second click on the same cell reopens it:\n{}",
        driver.screen()
    );
    assert!(
        driver.find_bounds("1-").is_some(),
        "and the marker flips back to open:\n{}",
        driver.screen()
    );
}

// ─── EditorWidget::continue_pending_syntax driven from AppLogic::tick ──────

/// A plain-`AppLogic` host with one `EditorWidget` and no `View`/
/// `FrameTree` of its own — the "plain `AppLogic` app" embedding shape
/// `docs/EDITOR_WIDGET_EMBEDDING.md` documents — whose own `tick` drives
/// `EditorWidget::continue_pending_syntax` exactly as that doc's
/// "Finishing a parse that ran out of budget" section describes.
#[cfg(feature = "syntax")]
mod syntax_tick_demo {
    use quadraui::app::EditorWidget;
    use quadraui::{AppLogic, Backend, DrawsPrimitives, Reaction, Rect, UiEvent};
    use quadraui_syntax::{ParseClock, Syntax, SyntaxLanguage};
    use std::time::Duration;

    /// A [`ParseClock`] that reports elapsed time by call count rather
    /// than wall time, so a test can force `Syntax::parse_budget` to run
    /// out on a step count reproducible on any machine — the same
    /// approach `quadraui-syntax/tests/incremental.rs`'s own (private)
    /// `StepClock` uses.
    pub struct StepClock {
        allow: u32,
        calls: u32,
    }

    impl StepClock {
        pub fn new(allow: u32) -> Self {
            Self { allow, calls: 0 }
        }
    }

    impl ParseClock for StepClock {
        fn start(&mut self) {
            self.calls = 0;
        }

        fn elapsed(&mut self) -> Duration {
            self.calls += 1;
            if self.calls > self.allow {
                Duration::from_secs(1)
            } else {
                Duration::ZERO
            }
        }
    }

    /// Enough statements that tree-sitter's own internal parse-action
    /// counter — which drives the progress callback every 100 operations
    /// — crosses a [`StepClock`]'s `allow` threshold several times over,
    /// so draining a cancelled parse of this text takes several
    /// `Syntax::continue_parse` calls, not just one.
    pub fn pathological_rust(statements: usize) -> String {
        let mut text = String::from("fn f() {\n");
        for i in 0..statements {
            text.push_str(&format!("    let v{i} = {i};\n"));
        }
        text.push_str("}\n");
        text
    }

    pub struct SyntaxTickDemo {
        pub editor: EditorWidget,
    }

    impl SyntaxTickDemo {
        /// Attaches a `Syntax` rigged so its very first parse — of
        /// [`pathological_rust`]'s own fixture — is already cancelled by
        /// the time [`EditorWidget::with_syntax`] returns.
        pub fn new() -> Self {
            let mut syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
            syntax.set_parse_budget(Some(Duration::from_millis(1)));
            syntax.set_parse_clock(Box::new(StepClock::new(2)));
            let editor = EditorWidget::vim("syntax-tick-editor", &pathological_rust(2000))
                .with_syntax(syntax);
            Self { editor }
        }

        fn editor_rect(backend: &dyn Backend) -> Rect {
            let vp = backend.viewport();
            Rect::new(0.0, 0.0, vp.width, vp.height)
        }
    }

    impl AppLogic for SyntaxTickDemo {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let rect = Self::editor_rect(backend);
            backend.draw_primitive(rect, &self.editor.descriptor(rect));
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            let rect = Self::editor_rect(backend);
            self.editor.handle_ui_event(&event, rect, true);
            Reaction::Redraw
        }

        /// Exactly the "plain `AppLogic` app" `tick` shape
        /// `docs/EDITOR_WIDGET_EMBEDDING.md` shows: redraw once
        /// `continue_pending_syntax` reports the parse finished, ask to be
        /// woken again soon otherwise, and do nothing once there's
        /// nothing pending.
        fn tick(&mut self, _backend: &mut dyn Backend) -> Reaction {
            if !self.editor.pending_syntax() {
                return Reaction::Continue;
            }
            if self.editor.continue_pending_syntax() {
                Reaction::Redraw
            } else {
                Reaction::RedrawAfter(Duration::from_millis(1))
            }
        }
    }
}

/// A parse cancelled by its budget leaves the screen showing the file's
/// text with no syntax colour yet (`Syntax::is_stale`'s own doc); calling
/// nothing but `TuiDriver::tick` — no key, no click — must still drive it
/// to completion and repaint the keyword colour once it does, proving
/// `EditorWidget::continue_pending_syntax` is reachable from an
/// `AppLogic::tick` with no further input at all.
#[cfg(feature = "syntax")]
#[test]
fn editor_widget_continues_a_stale_parse_from_tick_alone() {
    let mut driver = TuiDriver::new(syntax_tick_demo::SyntaxTickDemo::new(), 60, 10);
    let screen = driver.screen();
    assert!(driver.screen_contains("fn f"), "{screen}");
    assert!(
        driver.app().editor.pending_syntax(),
        "the rigged budget should have cancelled the very first parse:\n{screen}"
    );

    let theme = quadraui::Theme::default();
    let keyword_fg = quadraui::tui::ratatui_color(theme.accent_fg);
    let fn_cell = driver.find_bounds("fn f").expect("`fn` painted");
    let fn_style = driver
        .style_at(fn_cell.x as u16 + 1, fn_cell.y as u16)
        .expect("styled cell");
    assert_ne!(
        fn_style.fg, keyword_fg,
        "nothing should be highlighted while the parse is still pending:\n{screen}"
    );

    for _ in 0..10_000 {
        if !driver.app().editor.pending_syntax() {
            break;
        }
        driver.tick();
    }
    assert!(
        !driver.app().editor.pending_syntax(),
        "continue_pending_syntax, driven only by tick, never finished"
    );

    let fn_style = driver
        .style_at(fn_cell.x as u16 + 1, fn_cell.y as u16)
        .expect("styled cell");
    assert_eq!(
        fn_style.fg,
        keyword_fg,
        "ticks alone, with no further key, should finish the parse and repaint \
         the keyword colour:\n{}",
        driver.screen()
    );
}

// ── Rust-native style-classes pilot (`tui_style_classes`) ─────────────────

/// Resting paint: the "Save" button's own bracket colour, unhovered. The
/// `"primary"` class [`style_classes_demo::StyleClassesDemo`] defines has
/// no base `border` token (only its `hover` branch sets one — see that
/// module's own doc), so this is plain `Theme::border_fg`, same as the
/// unclassed "Cancel" button's.
#[test]
fn style_classes_demo_paints_the_classed_buttons_at_rest() {
    let driver = TuiDriver::new(StyleClassesDemo::new(), 60, 6);
    let screen = driver.screen();
    assert!(driver.screen_contains("Save"), "{screen}");
    assert!(driver.screen_contains("Apply"), "{screen}");
    assert!(driver.screen_contains("Cancel"), "{screen}");
}

/// The core proof: hovering a button styled with the `"primary"` class
/// changes its bracket colour, because the class's own `hover` branch
/// sets [`quadraui::StyleOverride::border`] — a token `Button`'s own
/// built-in paint never varies with hover on its own (only the fill
/// does). Reverting the demo's `resolve(is_hovered, …)` call to a
/// constant `false` makes this fail, because the bracket colour would
/// then never move off its resting value.
#[test]
fn style_classes_demo_hover_changes_the_classed_buttons_bracket_colour() {
    let mut driver = TuiDriver::new(StyleClassesDemo::new(), 60, 6);

    // "Apply", not "Save" — "Save" is the demo's initially-*focused*
    // button, and `is_focused` already picks the accent-coloured bracket
    // ahead of any `border` override (same precedence `Button`'s own
    // `cell_paint` always uses), which would mask the hover branch this
    // test exists to pin.
    let (ax, ay) = driver
        .find("Apply")
        .unwrap_or_else(|| panic!("Apply should be painted:\n{}", driver.screen()));
    let (bx, by) = (ax - 2.0, ay);
    let resting = driver
        .style_at(bx as u16, by as u16)
        .expect("bracket cell should be on screen");

    driver.mouse_move(bx, by);
    driver.render();
    let hovered = driver
        .style_at(bx as u16, by as u16)
        .expect("bracket cell should still be on screen while hovered");

    assert_ne!(
        hovered.fg,
        resting.fg,
        "hovering a \"primary\"-classed button must repaint its bracket \
         through the class's own hover branch:\n{}",
        driver.screen()
    );
}

/// The unclassed "Cancel" button has no `"primary"` class applied, so its
/// bracket colour must stay fixed under hover even though `Button`'s own
/// built-in fill tint still applies — the class's `hover` branch is the
/// only thing in this demo that ever moves a bracket colour.
#[test]
fn style_classes_demo_hover_does_not_change_the_unclassed_buttons_bracket_colour() {
    let mut driver = TuiDriver::new(StyleClassesDemo::new(), 60, 6);

    let (cx, cy) = driver
        .find("Cancel")
        .unwrap_or_else(|| panic!("Cancel should be painted:\n{}", driver.screen()));
    // The bracket sits two cells to the left of the label's own
    // position, `find`'s own reported top-left corner of the needle.
    let bx = cx - 2.0;
    let resting = driver
        .style_at(bx as u16, cy as u16)
        .expect("Cancel's bracket cell should be on screen");

    driver.mouse_move(cx, cy);
    driver.render();
    let hovered = driver
        .style_at(bx as u16, cy as u16)
        .expect("Cancel's bracket cell should still be on screen while hovered");

    assert_eq!(
        hovered.fg,
        resting.fg,
        "hovering the unclassed button must not move its bracket colour:\n{}",
        driver.screen()
    );
}

/// Clicking a button still activates it — the style-class wiring sits
/// purely around the paint call and must not disturb routing.
#[test]
fn style_classes_demo_click_still_activates_a_classed_button() {
    let mut driver = TuiDriver::new(StyleClassesDemo::new(), 60, 6);
    driver.set_double_click_folding(false);

    let (x, y) = driver
        .find("Save")
        .unwrap_or_else(|| panic!("Save should be painted:\n{}", driver.screen()));
    driver.click(x, y);

    assert!(
        driver.screen_contains("Activated Save"),
        "{}",
        driver.screen()
    );
}

// ── Rust-native style-classes pilot, second primitive (`tui_switch_style`) ─

/// The driver's own fixed viewport, matched against
/// [`switch_style_demo::SwitchStyleDemo::body_rect`]'s math by every test
/// below — `Switch` paints no text label [`TuiDriver::find`] could locate,
/// so these tests resolve each switch's own rect the same way the demo's
/// `render` does, rather than hardcoding coordinates of their own.
const SWITCH_STYLE_COLS: u16 = 60;
const SWITCH_STYLE_ROWS: u16 = 6;

/// `index`'s switch rect, computed exactly like
/// [`switch_style_demo::SwitchStyleDemo::render`] computes it for a
/// [`SWITCH_STYLE_COLS`]x[`SWITCH_STYLE_ROWS`] viewport (one line's worth
/// of status bar at the bottom, per
/// [`switch_style_demo::SwitchStyleDemo::body_rect`]).
fn switch_style_rect(index: usize) -> quadraui::Rect {
    let body = quadraui::Rect::new(
        0.0,
        0.0,
        f32::from(SWITCH_STYLE_COLS),
        f32::from(SWITCH_STYLE_ROWS) - 1.0,
    );
    switch_style_demo::SwitchStyleDemo::switch_rect(index, body)
}

/// Resting paint: every switch starts off, so each one's track reads
/// `[● ]` (knob beside the opening bracket) regardless of which switch is
/// classed — the class only ever touches colour, never the glyphs.
#[test]
fn switch_style_demo_paints_every_switch_off_at_rest() {
    let driver = TuiDriver::new(SwitchStyleDemo::new(), SWITCH_STYLE_COLS, SWITCH_STYLE_ROWS);
    let screen = driver.screen();
    for index in 0..3 {
        let rect = switch_style_rect(index);
        let y = rect.y as usize;
        let x0 = rect.x as usize;
        let track: String = screen
            .lines()
            .nth(y)
            .map(|line| line.chars().skip(x0).take(rect.width as usize).collect())
            .unwrap_or_default();
        assert_eq!(track, "[● ]", "switch {index} track:\n{screen}");
    }
}

/// The core proof: hovering a switch styled with the `"accent-switch"`
/// class changes its bracket colour, because the class's own `hover`
/// branch sets [`quadraui::StyleOverride::border`] — a token `Switch`'s
/// own cell painter never varies with hover on its own (only `focused`/
/// `disabled` move it). Reverting the demo's `resolve(is_hovered, …)`
/// call to a constant `false` makes this fail, because the bracket colour
/// would then never move off its resting value.
#[test]
fn switch_style_demo_hover_changes_the_classed_switchs_bracket_colour() {
    let mut driver = TuiDriver::new(SwitchStyleDemo::new(), SWITCH_STYLE_COLS, SWITCH_STYLE_ROWS);

    // Index 1 ("Auto-save"), not index 0 ("Notifications") — index 0 is
    // the demo's initially-*focused* switch, and `focused` already picks
    // the accent-coloured bracket ahead of any `border` override (same
    // precedence `Switch`'s own `cell_paint` always uses), which would
    // mask the hover branch this test exists to pin.
    let rect = switch_style_rect(1);
    let (bx, by) = (rect.x as u16, rect.y as u16);
    let resting = driver
        .style_at(bx, by)
        .expect("bracket cell should be on screen");

    driver.mouse_move(f32::from(bx), f32::from(by));
    driver.render();
    let hovered = driver
        .style_at(bx, by)
        .expect("bracket cell should still be on screen while hovered");

    assert_ne!(
        hovered.fg,
        resting.fg,
        "hovering an \"accent-switch\"-classed switch must repaint its \
         bracket through the class's own hover branch:\n{}",
        driver.screen()
    );
}

/// The unclassed "Telemetry" switch (index 2) has no `"accent-switch"`
/// class applied, so its bracket colour must stay fixed under hover.
#[test]
fn switch_style_demo_hover_does_not_change_the_unclassed_switchs_bracket_colour() {
    let mut driver = TuiDriver::new(SwitchStyleDemo::new(), SWITCH_STYLE_COLS, SWITCH_STYLE_ROWS);

    let rect = switch_style_rect(2);
    let (bx, by) = (rect.x as u16, rect.y as u16);
    let resting = driver
        .style_at(bx, by)
        .expect("Telemetry's bracket cell should be on screen");

    driver.mouse_move(f32::from(bx), f32::from(by));
    driver.render();
    let hovered = driver
        .style_at(bx, by)
        .expect("Telemetry's bracket cell should still be on screen while hovered");

    assert_eq!(
        hovered.fg,
        resting.fg,
        "hovering the unclassed switch must not move its bracket colour:\n{}",
        driver.screen()
    );
}

/// Clicking a switch still toggles it — the style-class wiring sits
/// purely around the paint call and must not disturb routing.
#[test]
fn switch_style_demo_click_still_toggles_a_classed_switch() {
    let mut driver = TuiDriver::new(SwitchStyleDemo::new(), SWITCH_STYLE_COLS, SWITCH_STYLE_ROWS);
    driver.set_double_click_folding(false);

    let rect = switch_style_rect(0);
    driver.click(rect.x + 1.0, rect.y);

    assert!(
        driver.screen_contains("Notifications on"),
        "{}",
        driver.screen()
    );
}

/// Settings dialog: opened via the gear icon pinned to the bottom of the
/// activity bar (`ShellConfig::with_bottom_items`), matching the Electron
/// reference's own `bottomItems: [{ id: "settings", iconName:
/// "settings-gear", ... }]`. Exercises every real control the Electron
/// reference's own settings form has — a row-limit `Select`, an
/// auto-complete `Switch`, word-wrap/line-numbers checkboxes
/// (`FieldKind::Toggle`), and a connection-string-template `TextArea` —
/// and proves the draft/commit split: Cancel must discard every change,
/// Save must persist all of them. Coordinates are never hardcoded, per
/// this file's own convention — every click target comes from
/// `TuiDriver::find`.
#[test]
fn db_client_app_settings_dialog_round_trip() {
    let app = DbClientApp::new();
    let config = app.config();
    let mut driver = driver_with_shell(app, config, 120, 40);

    // ── Open via the activity bar's gear icon ────────────────────────────
    let (x, y) = driver.find("S │").unwrap_or_else(|| {
        panic!(
            "the Settings gear icon should be painted:\n{}",
            driver.screen()
        )
    });
    let reaction = driver.click(x, y);
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "clicking the gear icon must redraw"
    );

    let opened = driver.screen();
    assert!(
        opened.contains("Settings"),
        "dialog title should show:\n{opened}"
    );
    assert!(
        opened.contains("Row limit") && opened.contains("100 rows"),
        "the row-limit Select should show its default:\n{opened}"
    );
    assert!(
        opened.contains("Auto-complete") && opened.contains("[ \u{25cf}]"),
        "the auto-complete Switch should start on:\n{opened}"
    );
    assert!(
        opened.contains("Word wrap") && opened.contains("Line numbers"),
        "the word-wrap/line-numbers checkboxes should show:\n{opened}"
    );
    assert!(
        opened.contains("Connection string") && opened.contains("postgres://"),
        "the connection-string TextArea should show its default template:\n{opened}"
    );

    // ── Change every field, then Cancel — nothing must persist ──────────
    let (x, y) = driver
        .find("100 rows")
        .expect("row-limit Select should be clickable");
    // `Select::handle`'s own doc: "on a cell grid, a field press...
    // advances to the next option directly" — one click moves it from
    // the default (idx 1, "100 rows") to idx 2, "250 rows".
    driver.click(x, y);
    assert!(
        driver.screen_contains("250 rows"),
        "clicking the row-limit Select should advance it:\n{}",
        driver.screen()
    );

    let (x, y) = driver
        .find("Auto-complete")
        .expect("Auto-complete label should be painted");
    driver.click(x + 20.0, y);
    assert!(
        driver.screen_contains("[\u{25cf} ]"),
        "clicking the Switch should flip it off:\n{}",
        driver.screen()
    );

    let (x, y) = driver
        .find("Word wrap")
        .expect("Word wrap label should be painted");
    driver.click(x + 20.0, y);
    let before_cancel = driver.screen();
    assert!(
        before_cancel.contains("Word wrap          [x]"),
        "clicking the Word wrap checkbox should check it:\n{before_cancel}"
    );

    let (x, y) = driver
        .find("Cancel")
        .expect("Cancel button should be painted");
    driver.click(x, y);
    assert!(
        !driver.screen_contains("Settings"),
        "Cancel must close the dialog:\n{}",
        driver.screen()
    );

    let (x, y) = driver
        .find("S │")
        .expect("gear icon should still be painted");
    driver.click(x, y);
    let reopened_after_cancel = driver.screen();
    assert!(
        reopened_after_cancel.contains("100 rows"),
        "Cancel must have discarded the row-limit change — reopening \
         should show the original default, not 250 rows:\n{reopened_after_cancel}"
    );
    assert!(
        reopened_after_cancel.contains("[ \u{25cf}]"),
        "Cancel must have discarded the Switch change:\n{reopened_after_cancel}"
    );
    assert!(
        reopened_after_cancel.contains("Word wrap          [ ]"),
        "Cancel must have discarded the Word wrap checkbox change:\n{reopened_after_cancel}"
    );

    // ── Change every field again, then Save — every change must persist ──
    let (x, y) = driver
        .find("100 rows")
        .expect("row-limit Select should be clickable");
    driver.click(x, y);
    let (x, y) = driver
        .find("Auto-complete")
        .expect("Auto-complete label should be painted");
    driver.click(x + 20.0, y);
    let (x, y) = driver
        .find("Word wrap")
        .expect("Word wrap label should be painted");
    driver.click(x + 20.0, y);

    let (x, y) = driver.find("Save").expect("Save button should be painted");
    let reaction = driver.click(x, y);
    assert_eq!(reaction, Reaction::Redraw, "Save must redraw");
    let saved = driver.screen();
    assert!(
        !saved.contains("Row limit"),
        "Save must close the dialog:\n{saved}"
    );
    assert!(
        saved.contains("Settings saved"),
        "Save should confirm with a real toast, matching the New \
         Connection dialog's own 'Connected: ...' toast convention:\n{saved}"
    );

    let (x, y) = driver
        .find("S │")
        .expect("gear icon should still be painted");
    driver.click(x, y);
    let reopened_after_save = driver.screen();
    assert!(
        reopened_after_save.contains("250 rows"),
        "Save must have committed the row-limit change — reopening \
         should show 250 rows, not the stale default:\n{reopened_after_save}"
    );
    assert!(
        reopened_after_save.contains("[\u{25cf} ]"),
        "Save must have committed the Switch change:\n{reopened_after_save}"
    );
    assert!(
        reopened_after_save.contains("Word wrap          [x]"),
        "Save must have committed the Word wrap checkbox change:\n{reopened_after_save}"
    );
}

/// The real `File`/`Edit`/`View`/`Query`/`Help` application menu
/// (`AppMenu`, via `build_app_menu`) — on TUI (no `BackendCaps::native_menu`)
/// this is `AppMenu`'s own painted-in-window degrade, a real row above the
/// `CommandCenter` strip, not `Unsupported`. Exercises three real items —
/// `File > New Query`, `View > Toggle Sidebar`, and `Query > Run Query` —
/// each asserting the exact same effect its existing button/shortcut
/// already produces, never a second implementation of what the action does.
/// `Query > Run Query`'s coverage also exercises a second `View > Toggle
/// Sidebar` round trip while the background task is still in flight, to
/// prove the rest of the UI stays interactive rather than blocking on it.
#[test]
fn db_client_app_menu_bar_commands() {
    let app = DbClientApp::new();
    let config = app.config();
    let mut driver = driver_with_shell(app, config, 120, 40);

    let initial = driver.screen();
    assert!(
        initial.contains("File")
            && initial.contains("Edit")
            && initial.contains("View")
            && initial.contains("Query")
            && initial.contains("Help"),
        "the real application menu bar should paint on TUI's own \
         (non-native) AppMenu degrade:\n{initial}"
    );

    // ── File > New Query: same effect as the editor's own blank tab ─────
    let before_new_query = driver.screen();
    let tabs_before = before_new_query.matches("New Query").count();
    let (x, y) = driver
        .find("File")
        .expect("File menu label should be painted");
    driver.click(x, y);
    assert!(
        driver.screen_contains("New Query") && driver.screen_contains("Ctrl+T"),
        "the File dropdown should list New Query with its accelerator:\n{}",
        driver.screen()
    );
    let (x, y) = driver
        .find("New Query")
        .expect("New Query item should be clickable");
    let reaction = driver.click(x, y);
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "activating a menu item must redraw"
    );
    let after_new_query = driver.screen();
    assert!(
        after_new_query.matches("New Query").count() > tabs_before,
        "File > New Query must open a real new blank query tab, the same \
         one `DbClientApp::new_query_tab` opens for its Ctrl+T \
         accelerator:\n{after_new_query}"
    );
    assert!(
        after_new_query.contains("type a SQL query"),
        "the new tab's editor must show the placeholder — a genuinely \
         blank tab, not a copy of the previous one's SQL:\n{after_new_query}"
    );

    // ── View > Toggle Sidebar: same effect as the Ctrl+B accelerator ────
    assert!(
        driver.screen_contains("CONNECTIONS"),
        "the sidebar should start visible:\n{}",
        driver.screen()
    );
    let (x, y) = driver
        .find("View")
        .expect("View menu label should be painted");
    driver.click(x, y);
    let (x, y) = driver
        .find("Toggle Sidebar")
        .expect("Toggle Sidebar item should be clickable");
    driver.click(x, y);
    let after_toggle = driver.screen();
    assert!(
        !after_toggle.contains("CONNECTIONS"),
        "View > Toggle Sidebar must hide the sidebar, the same real \
         `ShellView::toggle_sidebar` call its Ctrl+B accelerator makes:\n{after_toggle}"
    );

    // Toggle back on via the same menu item, proving it is a real toggle.
    let (x, y) = driver
        .find("View")
        .expect("View menu label should be painted");
    driver.click(x, y);
    let (x, y) = driver
        .find("Toggle Sidebar")
        .expect("Toggle Sidebar item should be clickable");
    driver.click(x, y);
    assert!(
        driver.screen_contains("CONNECTIONS"),
        "a second View > Toggle Sidebar must show the sidebar again:\n{}",
        driver.screen()
    );

    // ── Query > Run Query: same effect as the toolbar's own Run button ──
    let before_run = driver.screen();
    let runs_before = before_run.matches("ran query on users").count();
    let (x, y) = driver
        .find("Query")
        .expect("Query menu label should be painted");
    driver.click(x, y);
    assert!(
        driver.screen_contains("Run Query") && driver.screen_contains("Ctrl+Enter"),
        "the Query dropdown should list Run Query with its accelerator:\n{}",
        driver.screen()
    );
    let (x, y) = driver
        .find("Run Query")
        .expect("Run Query item should be clickable");
    driver.click(x, y);
    assert!(
        driver.screen_contains("running…"),
        "Query > Run Query must start the same background task the \
         toolbar's own Run button does — showing a running state \
         immediately rather than blocking:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("Running…"),
        "the toolbar's own Run button must also flip to its \
         `query_running` label while the background task is in \
         flight:\n{}",
        driver.screen()
    );
    // Prove the rest of the UI stays interactive while
    // `DbClientApp::run_query`'s background task is still pending: no
    // `pump_user_events` call has happened yet, so the task's result
    // cannot have landed — `self.query_task` is still `Some` — and this
    // click is dispatched synchronously through the same `dispatch_event`
    // path every other click in this test uses, never touching the
    // background-task queue. Toggling the sidebar here and seeing it take
    // effect immediately is the proof the click wasn't queued behind, or
    // blocked by, the in-flight query.
    let (x, y) = driver
        .find("View")
        .expect("View menu label should be painted while a query runs");
    driver.click(x, y);
    let (x, y) = driver
        .find("Toggle Sidebar")
        .expect("Toggle Sidebar item should be clickable while a query runs");
    driver.click(x, y);
    let while_running = driver.screen();
    assert!(
        !while_running.contains("CONNECTIONS"),
        "View > Toggle Sidebar must still hide the sidebar immediately \
         even while Query > Run Query's background task is in flight — \
         the UI thread was never blocked waiting on it:\n{while_running}"
    );
    assert!(
        while_running.contains("running…") && while_running.contains("Running…"),
        "the query must still be running (no `pump_user_events` call has \
         happened yet to deliver its result) at the moment the sidebar \
         toggle took effect, proving the two happened concurrently:\n{while_running}"
    );
    // Toggle the sidebar back on via the same menu item, leaving the UI
    // in the state the rest of this test (and `screen_contains("CONNECTIONS")`
    // assumptions elsewhere) expects.
    let (x, y) = driver
        .find("View")
        .expect("View menu label should be painted while a query runs");
    driver.click(x, y);
    let (x, y) = driver
        .find("Toggle Sidebar")
        .expect("Toggle Sidebar item should be clickable while a query runs");
    driver.click(x, y);
    assert!(
        driver.screen_contains("CONNECTIONS"),
        "a second View > Toggle Sidebar must restore the sidebar, still \
         while the query is in flight:\n{}",
        driver.screen()
    );
    // `DbClientApp::run_query`'s background task runs on a real thread;
    // wait (bounded, real wall-clock time) for its result to land on the
    // backend's `UiEvent::User` queue rather than assuming it's already
    // there.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let after_run = loop {
        driver.pump_user_events();
        let screen = driver.screen();
        if screen.matches("ran query on users").count() > runs_before {
            break screen;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "Query > Run Query's background task never delivered a result:\n{screen}"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    };
    assert!(
        after_run.matches("ran query on users").count() > runs_before,
        "Query > Run Query must re-run the active query, the same \
         `DbClientApp::run_query` the toolbar's own Run button calls — \
         appending a new Output-tab log line:\n{after_run}"
    );
}

/// The File dropdown's own placement overlaps the sidebar's connection
/// combo and List/Grid view toggle (both paint in the same top-left
/// region the cascade opens over). `AppMenu::render`'s own doc: a host
/// whose later content can spatially overlap the dropdown should paint
/// the bar early and the cascade last through `AppMenu::render_dropdown`,
/// which is exactly what `DbClientApp::render_content` now does — the
/// bar strip paints first (through `build_menu_bar().present`), the
/// sidebar/tab-strip/toolbar/editor/status-bar paint in between, and the
/// dropdown cascade paints last, in the overlay section. Before that
/// reorder, the single early `self.menu.render(...)` call painted the
/// cascade before the sidebar, so the sidebar's own content painted over
/// it — on TUI's cell grid that shows up as the dropdown's lower rows
/// (whichever ones the sidebar's combo/toggle/tree happen to land on)
/// getting their characters overwritten by sidebar glyphs instead of a
/// pixel blend, but it is the same underlying bug and still observable
/// headlessly: "Close Tab"/"Ctrl+W" and "Quit" silently vanish from the
/// screen because the sidebar's "List"/"Grid" buttons and tree rows paint
/// into those cells afterward.
#[test]
fn db_client_app_file_menu_paints_intact_over_sidebar() {
    let app = DbClientApp::new();
    let config = app.config();
    let mut driver = driver_with_shell(app, config, 120, 40);
    assert!(
        driver.screen_contains("CONNECTIONS") && driver.screen_contains("[ G"),
        "the sidebar (with its connections tree and List/Grid toggle) \
         should start visible, so the dropdown this test opens actually \
         spatially overlaps it:\n{}",
        driver.screen()
    );

    let (x, y) = driver
        .find("File")
        .expect("File menu label should be painted");
    driver.click(x, y);
    let opened = driver.screen();
    assert!(
        opened.contains("New Query") && opened.contains("Ctrl+T"),
        "the File dropdown's first row must paint intact over the sidebar:\n{opened}"
    );
    assert!(
        opened.contains("Save Query") && opened.contains("Ctrl+S"),
        "the File dropdown's second row must paint intact over the sidebar:\n{opened}"
    );
    assert!(
        opened.contains("Close Tab") && opened.contains("Ctrl+W"),
        "the File dropdown's third row — where the sidebar's connection \
         combo box previously bled through — must paint intact, not \
         corrupted by the sidebar underneath it:\n{opened}"
    );
    assert!(
        opened.contains("Quit"),
        "the File dropdown's last row — where the sidebar's List/Grid \
         toggle previously bled through — must paint intact, not \
         corrupted by the sidebar underneath it:\n{opened}"
    );
}

/// `DbClientApp::new()` (what every other test in this file builds)
/// must leave Nerd Font detection untouched — `TuiBackend` itself
/// already covers its own conservative `false` default elsewhere; this
/// only needs to confirm the app's own opt-in doesn't leak in
/// uninvited, since every fallback-text assertion in this file
/// (`"DB"`, `"TBL"`, the Grid-toggle label, …) depends on it staying
/// off here.
#[test]
fn db_client_app_default_construction_leaves_nerd_fonts_untouched() {
    let app = DbClientApp::new();
    let config = app.config();
    let driver = driver_with_shell(app, config, 120, 40);
    assert!(
        !driver.backend().nerd_fonts_enabled(),
        "plain `DbClientApp::new()` must not guess Nerd Font support — \
         only `with_os_nerd_fonts_guess` opts in"
    );
}

/// [`DbClientApp::with_os_nerd_fonts_guess`] end to end: confirms the
/// opt-in actually flips `Backend::nerd_fonts_enabled()` by the time
/// `setup()` runs, not just that it compiles.
#[test]
fn db_client_app_os_nerd_fonts_guess_enables_on_non_windows() {
    let app = DbClientApp::new().with_os_nerd_fonts_guess();
    let config = app.config();
    let driver = driver_with_shell(app, config, 120, 40);
    assert_eq!(
        driver.backend().nerd_fonts_enabled(),
        !cfg!(target_os = "windows"),
        "the OS guess should match vimcode's own TUI heuristic: on by \
         default except on Windows"
    );
}

/// Every cell a braille-degraded ER-diagram edge line touches shares its
/// background with genuinely empty canvas space, not a mismatched
/// `theme.background` default — `db_client_app.rs`'s own `build_er_canvas`
/// declares an explicit whole-canvas background fill first (`canvas.rs`'s
/// own "background fill declared before a label" pattern) specifically so
/// these agree. Before that fill existed, every braille cell painted
/// `theme.background` while the untouched canvas cells around it kept
/// whatever the frame clear used, visible as a seam around every edge
/// line and column row.
#[test]
fn db_client_app_er_diagram_edge_lines_match_the_canvas_background() {
    let app = DbClientApp::new();
    let config = app.config();
    let mut driver = driver_with_shell(app, config, 120, 40);
    driver.ctrl_char('k');
    let (x, y) = driver.find("Open ER diagram").unwrap_or_else(|| {
        panic!(
            "palette should list the Open ER diagram action:\n{}",
            driver.screen()
        )
    });
    driver.click(x, y);
    driver.press_named(NamedKey::Enter);

    let screen = driver.screen();
    // The *last* (bottom-most) braille cell, not the first — an edge
    // line's dots nearest a table's header row can legitimately share
    // the header's own solid fill colour, which is not the bug this
    // test guards against. The lines this diagram draws run well below
    // every card by the bottom of the canvas, clear of any card fill.
    let (row, col) = screen
        .lines()
        .enumerate()
        .filter_map(|(row, line)| {
            line.chars()
                .position(|c| ('\u{2800}'..='\u{28ff}').contains(&c))
                .map(|col| (row, col))
        })
        .last()
        .unwrap_or_else(|| panic!("a braille-degraded edge line should be painted:\n{screen}"));

    let line_bg = driver
        .style_at(col as u16, row as u16)
        .expect("the braille cell should be on screen")
        .bg;
    // Far right of the canvas pane, well clear of any table card or edge
    // line — genuinely untouched canvas space on this row.
    let empty_bg = driver
        .style_at(95, row as u16)
        .expect("the far-right canvas column should be on screen")
        .bg;
    assert_eq!(
        line_bg, empty_bg,
        "a braille edge-line cell's background should match untouched \
         canvas space, not a mismatched default:\n{screen}"
    );
}

/// A column whose name/type text is wider than its half of the card
/// clips with a trailing `…` instead of running into the adjacent
/// column's text — `DrawOp::TextRun`'s own `rect` isn't used for
/// clipping on TUI (only an active `PushClip` is, per `canvas.rs`'s own
/// module doc), so Pass 2 paints every `TextRun` in declared order with
/// no per-op bound, and a later column's text simply overwrites an
/// earlier column's trailing cells wherever they'd otherwise collide.
/// `er_table_ops` truncates each column's name/type text itself before
/// building the op, sized to the gap before the *next* column's text
/// actually starts (not the nominal half-card split), so the two never
/// collide.
#[test]
fn db_client_app_er_diagram_cards_are_wide_enough_for_every_column_to_fit_untruncated() {
    let app = DbClientApp::new();
    let config = app.config();
    let mut driver = driver_with_shell(app, config, 120, 40);
    driver.ctrl_char('k');
    let (x, y) = driver.find("Open ER diagram").unwrap_or_else(|| {
        panic!(
            "palette should list the Open ER diagram action:\n{}",
            driver.screen()
        )
    });
    driver.click(x, y);
    driver.press_named(NamedKey::Enter);

    let screen = driver.screen();
    // Longest name/type pairs across the mock tables — `er_card_width`
    // sizes each card from its own longest column, so every one of
    // these should show in full rather than truncating with an `…`.
    for needle in ["created_at", "TIMESTAMP", "placed_at", "total_cents"] {
        assert!(
            screen.contains(needle),
            "\"{needle}\" should display in full now that the card is \
             sized to fit it, not truncated:\n{screen}"
        );
    }
    assert!(
        !screen.contains('…'),
        "nothing in this mock data is long enough to need truncation \
         once the card is sized to fit it:\n{screen}"
    );
    assert!(
        !screen.contains("created_atTIMESTAMP") && !screen.contains("placed_atTIMESTAMP"),
        "a column's name text must not run directly into the adjacent \
         type column's text with no boundary between them:\n{screen}"
    );
}

/// Consecutive ER diagram columns paint on adjacent terminal rows, not
/// with a blank row between them — `ER_ROW_H`'s own design-space value
/// (sized for a smooth GUI pixel surface) scales down to roughly two
/// character cells per row at a small terminal's auto-fit zoom, and
/// only the first of those two ever carries a glyph, so the second read
/// as an unexplained gap after every column. `er_table_ops` clamps row
/// height to one cell on a character grid so every row is immediately
/// followed by the next, same fix shape as the header-height one above.
#[test]
fn db_client_app_er_diagram_columns_have_no_blank_row_between_them() {
    let app = DbClientApp::new();
    let config = app.config();
    let mut driver = driver_with_shell(app, config, 120, 40);
    driver.ctrl_char('k');
    let (x, y) = driver.find("Open ER diagram").unwrap_or_else(|| {
        panic!(
            "palette should list the Open ER diagram action:\n{}",
            driver.screen()
        )
    });
    driver.click(x, y);
    driver.press_named(NamedKey::Enter);

    let screen = driver.screen();
    let (_, name_row) = driver
        .find("name")
        .unwrap_or_else(|| panic!("the \"name\" column should be painted:\n{screen}"));
    let (_, email_row) = driver
        .find("email")
        .unwrap_or_else(|| panic!("the \"email\" column should be painted:\n{screen}"));
    assert_eq!(
        email_row - name_row,
        1.0,
        "\"name\" and \"email\" are adjacent columns and should paint on \
         adjacent terminal rows, not with a blank row between them:\n{screen}"
    );
}

/// The ER diagram's table header is a single solid-blue row — not the
/// several-rows-tall bar a coarse character grid would otherwise degrade
/// [`ER_HEADER_H`]'s taller, GUI-proportional height into — with the
/// body's box-drawing border starting immediately below it, not around
/// it: the row directly above the first data row shows the header's
/// blue fill clear across the card, and the row directly above *that*
/// does not (the pre-fix regression this test pins: a one-row header
/// with no clearance let row 0's own text land exactly on the body's
/// top border line, corrupting both).
#[test]
fn db_client_app_er_diagram_header_is_one_row_with_body_only_border() {
    let app = DbClientApp::new();
    let config = app.config();
    let mut driver = driver_with_shell(app, config, 120, 40);
    driver.ctrl_char('k');
    let (x, y) = driver.find("Open ER diagram").unwrap_or_else(|| {
        panic!(
            "palette should list the Open ER diagram action:\n{}",
            driver.screen()
        )
    });
    driver.click(x, y);
    driver.press_named(NamedKey::Enter);

    let screen = driver.screen();
    let (px, py) = driver
        .find("🔑")
        .unwrap_or_else(|| panic!("a pk marker should be painted:\n{screen}"));
    // One row above the pk marker's own row is the body's top border;
    // one row above that is the header. Well right of the marker (past
    // its own glyph and the "id" label) stays inside the card but clear
    // of any text, so it shows the row's plain fill colour.
    let probe_col = px as u16 + 8;
    let header_row = py as u16 - 2;
    let border_row = py as u16 - 1;
    let header_bg = driver
        .style_at(probe_col, header_row)
        .expect("the header row should be on screen")
        .bg;
    let border_row_bg = driver
        .style_at(probe_col, border_row)
        .expect("the border row should be on screen")
        .bg;
    let header_blue = quadraui::tui::testing::Color::Rgb(0, 120, 212);
    assert_eq!(
        header_bg, header_blue,
        "the row above the body's top border should be the header's \
         solid blue fill:\n{screen}"
    );
    assert_ne!(
        border_row_bg, header_blue,
        "the body's own top border row should not carry the header's \
         blue fill — the border wraps the body only:\n{screen}"
    );
}

/// Zooming into the ER diagram such that a table card is only partly
/// within the canvas (its header scrolled above row 0, say) must not
/// make its border vanish — `paint_cells.rs`'s whole-cell fast path
/// (crisp box-drawing border) requires its *declared* rect to already
/// sit fully inside the canvas's clip, so an undipped card rect that is
/// merely partially visible fell back to the braille degrade for its
/// entire extent, including the part on screen — intermittently, since
/// it depends on the exact pan/zoom state. `er_table_ops` now clips
/// each rect to the canvas's own visible bounds before declaring it, so
/// the fast path always applies to whatever part is actually in view.
#[test]
fn db_client_app_er_diagram_card_keeps_a_crisp_border_when_partly_scrolled_out_of_view() {
    let app = DbClientApp::new();
    let config = app.config();
    let mut driver = driver_with_shell(app, config, 120, 40);
    driver.ctrl_char('k');
    let (x, y) = driver.find("Open ER diagram").unwrap_or_else(|| {
        panic!(
            "palette should list the Open ER diagram action:\n{}",
            driver.screen()
        )
    });
    driver.click(x, y);
    driver.press_named(NamedKey::Enter);

    // Zoom in anchored near the top of the canvas, repeatedly — this
    // pans cards' headers above the canvas's own top edge while their
    // bodies stay partly visible, the scenario that used to drop the
    // border entirely. Exactly which step leaves a card straddling the
    // edge depends on the canvas's height (the fit-to-view zoom it
    // starts from), so the border is checked after every step for as
    // long as a pk marker is still on screen, rather than once after a
    // fixed step count. The anchor is placed relative to the canvas's
    // own hint row, so it lands on the same canvas point whatever
    // height the shell chrome above it takes.
    let (_, hint_y) = driver.find("Drag to pan").unwrap_or_else(|| {
        panic!(
            "the ER diagram's hint row should be painted:\n{}",
            driver.screen()
        )
    });
    let center = Point::new(65.0, hint_y + 18.0);
    let mut zoomed_steps_with_pk = 0;
    for _ in 0..10 {
        driver.dispatch(UiEvent::Scroll {
            widget: None,
            delta: quadraui::ScrollDelta { x: 0.0, y: 1.0 },
            position: center,
        });
        if driver.find("🔑").is_none() {
            break;
        }
        zoomed_steps_with_pk += 1;
        let screen = driver.screen();
        assert!(
            screen.contains('┌')
                || screen.contains('└')
                || screen.contains('┐')
                || screen.contains('┘'),
            "a table card's border should still paint as real box-drawing \
             glyphs after {zoomed_steps_with_pk} zoom step(s), with cards \
             only partly visible, not vanish entirely:\n{screen}"
        );
    }
    assert!(
        zoomed_steps_with_pk >= 5,
        "a pk marker should stay on screen through several zoom steps, \
         or the scenario never reaches a partly-visible card (lasted \
         {zoomed_steps_with_pk} step(s)):\n{}",
        driver.screen()
    );
}

// ── `text_transform` style token (`tui_text_transform`) ───────────────────

/// The plain (first) button paints its lower-case label unchanged; the
/// `Uppercase`-overridden (second) button paints it upper-cased; the
/// `Capitalize`-overridden (third) paints it with its one word's first
/// letter upper-cased too — [`text_transform_demo::TextTransformDemo`]'s
/// own doc for why all three share the identical "save" label. Reverting
/// [`quadraui::with_scoped_style`]'s call in the demo to a bare
/// `draw_dyn` makes the second/third assertions fail, because the pushed
/// `Style::text_transform` would never reach `Button`'s own paint.
#[test]
fn text_transform_demo_paints_each_buttons_own_transform() {
    let driver = TuiDriver::new(TextTransformDemo::new(), 60, 6);
    let screen = driver.screen();
    assert!(
        driver.screen_contains("save"),
        "the plain button's label must paint unchanged:\n{screen}"
    );
    assert!(
        driver.screen_contains("SAVE"),
        "the Uppercase-overridden button's label must paint upper-cased:\n{screen}"
    );
    assert!(
        driver.screen_contains("Save"),
        "the Capitalize-overridden button's label must paint with its first \
         letter upper-cased:\n{screen}"
    );
}

/// Clicking a transformed button still activates it — the token sits
/// purely around the paint call and must not disturb routing or the
/// button's own (untransformed) id/label the app's own event handling
/// reads.
#[test]
fn text_transform_demo_click_still_activates_a_transformed_button() {
    let mut driver = TuiDriver::new(TextTransformDemo::new(), 60, 6);
    driver.set_double_click_folding(false);

    let (x, y) = driver
        .find("SAVE")
        .unwrap_or_else(|| panic!("SAVE should be painted:\n{}", driver.screen()));
    driver.click(x, y);

    assert!(
        driver.screen_contains("Activated button 2"),
        "{}",
        driver.screen()
    );
}

// ── `text_transform` on `TreeView` row labels (`tui_tree_text_transform`) ──

/// The top (plain) tree paints its row labels unchanged; the bottom
/// (`Uppercase`-overridden) tree paints the identical labels upper-cased
/// — [`tree_text_transform_demo::TreeTextTransformDemo`]'s own doc for
/// why both trees share the identical rows. Reverting the demo's
/// `with_scoped_style` call to a bare `draw_dyn` makes the second
/// assertion fail, because the pushed `Style::text_transform` would
/// never reach `TreeView`'s own paint.
#[test]
fn tree_text_transform_demo_paints_the_bottom_tree_uppercased() {
    let driver = TuiDriver::new(TreeTextTransformDemo::new(), 40, 10);
    let screen = driver.screen();
    assert!(
        driver.screen_contains("save draft"),
        "the plain tree's row label must paint unchanged:\n{screen}"
    );
    assert!(
        driver.screen_contains("SAVE DRAFT"),
        "the Uppercase-overridden tree's row label must paint upper-cased:\n{screen}"
    );
}

// ── `text_transform` on `DataTable` headers/cells
// (`tui_data_table_text_transform`) ────────────────────────────────────────

/// The top (plain) table paints its column headers and cell text
/// unchanged; the bottom (`Uppercase`-overridden) table paints the
/// identical header and cell text upper-cased —
/// [`data_table_text_transform_demo::DataTableTextTransformDemo`]'s own
/// doc for why both tables share identical columns/rows. Reverting the
/// demo's `with_scoped_style` call to a bare `draw_dyn` makes the
/// upper-cased assertions fail, because the pushed
/// `Style::text_transform` would never reach `DataTable`'s own
/// `paint_header`/`paint_cell`.
#[test]
fn data_table_text_transform_demo_paints_the_bottom_table_uppercased() {
    let driver = TuiDriver::new(DataTableTextTransformDemo::new(), 40, 12);
    let screen = driver.screen();
    assert!(
        driver.screen_contains("name") && driver.screen_contains("status"),
        "the plain table's headers must paint unchanged:\n{screen}"
    );
    assert!(
        driver.screen_contains("pod-a") && driver.screen_contains("running"),
        "the plain table's cell text must paint unchanged:\n{screen}"
    );
    assert!(
        driver.screen_contains("NAME") && driver.screen_contains("STATUS"),
        "the Uppercase-overridden table's headers must paint upper-cased:\n{screen}"
    );
    assert!(
        driver.screen_contains("POD-A") && driver.screen_contains("RUNNING"),
        "the Uppercase-overridden table's cell text must paint upper-cased:\n{screen}"
    );
}

// ── `text_transform` on `TreeTable` column-0 labels
// (`tui_tree_table_text_transform`) ─────────────────────────────────────────

/// The top (plain) tree table paints its column-0 label unchanged; the
/// bottom (`Uppercase`-overridden) one paints the identical label
/// upper-cased — proves `Style::text_transform` reaches `TreeTable`'s own
/// tree-cell paint path specifically, not just `DataTable`'s plain column
/// paint, since `TreeTable` routes column 0 through an indent/chevron
/// prefix before the same `paint_cell`/`draw_cell` every other column
/// uses. Reverting the demo's `with_scoped_style` call to a bare
/// `draw_dyn` makes the upper-cased assertion fail, because the pushed
/// `Style::text_transform` would never reach `TreeTable`'s own paint.
#[test]
fn tree_table_text_transform_demo_paints_the_bottom_tree_table_uppercased() {
    let driver = TuiDriver::new(TreeTableTextTransformDemo::new(), 40, 10);
    let screen = driver.screen();
    assert!(
        driver.screen_contains("save draft"),
        "the plain tree table's column-0 label must paint unchanged:\n{screen}"
    );
    assert!(
        driver.screen_contains("SAVE DRAFT"),
        "the Uppercase-overridden tree table's column-0 label must paint upper-cased:\n{screen}"
    );
}

/// `draw_editor_pane` scopes the SQL editor's border to a neutral
/// colour via `with_scoped_style` instead of a manual
/// `backend.set_theme`/restore pair — this pins both halves of that:
/// the editor's own border paints neutral (not the real accent every
/// other focused field uses), and the scoped override doesn't leak
/// into unrelated chrome painted later the same frame.
#[test]
fn db_client_app_editor_pane_scoped_style_does_not_leak_into_the_rest_of_the_frame() {
    let app = DbClientApp::new();
    let config = app.config();
    let driver = driver_with_shell(app, config, 120, 40);
    let screen = driver.screen();

    let (ex, ey) = driver
        .find("┌───")
        .unwrap_or_else(|| panic!("the editor's own top border should be painted:\n{screen}"));
    let editor_border_fg = driver
        .style_at(ex as u16, ey as u16)
        .expect("editor border cell should be on screen")
        .fg;
    assert_eq!(
        editor_border_fg,
        quadraui::tui::testing::Color::Rgb(58, 58, 58),
        "the permanently-focused SQL editor should get a neutral \
         (DIVIDER_COLOR) border, not the real accent:\n{screen}"
    );

    // A different, genuinely-focused control elsewhere in the same
    // frame should still show the real accent — proving the scoped
    // override restored correctly rather than leaking outward.
    let (cx, cy) = driver
        .find("Local Postgres")
        .unwrap_or_else(|| panic!("the sidebar's connection combo should be painted:\n{screen}"));
    let combo_fg = driver
        .style_at(cx as u16, cy as u16)
        .expect("sidebar combo cell should be on screen")
        .fg;
    assert_ne!(
        combo_fg, editor_border_fg,
        "the editor's neutral-border override must not leak into \
         unrelated chrome painted later the same frame:\n{screen}"
    );
}

/// Cmd+K opens the command palette exactly as Ctrl+K does — on macOS the
/// shortcut modifier is Cmd, and the Electron reference accepts either.
#[test]
fn db_client_app_cmd_k_opens_the_palette() {
    let app = DbClientApp::new();
    let config = app.config();
    let mut driver = driver_with_shell(app, config, 120, 40);
    assert!(!driver.screen_contains("Compare schema..."));
    driver.dispatch(quadraui::UiEvent::KeyPressed {
        key: quadraui::Key::Char('k'),
        modifiers: quadraui::Modifiers {
            cmd: true,
            ..Default::default()
        },
        repeat: false,
    });
    driver.render();
    assert!(
        driver.screen_contains("Compare schema..."),
        "Cmd+K must open the palette:\n{}",
        driver.screen()
    );
}

/// The New Connection dialog's connection-type radios sit on one row
/// (`RadioGroup::inline`), and clicking one selects it.
#[test]
fn db_client_app_new_connection_type_radios_are_inline() {
    let app = DbClientApp::new();
    let config = app.config();
    let mut driver = driver_with_shell(app, config, 120, 40);
    driver.ctrl_char('n');
    driver.render();
    let sqlite = driver.find_bounds("SQLite").expect("SQLite option");
    let mysql = driver.find_bounds("MySQL").expect("MySQL option");
    assert_eq!(
        sqlite.y,
        mysql.y,
        "the type options share one row:\n{}",
        driver.screen()
    );
    driver.click(mysql.x, mysql.y);
    driver.render();
    assert!(
        driver.screen_contains("(\u{2022}) MySQL"),
        "clicking MySQL selects it:\n{}",
        driver.screen()
    );
}

/// Edit ▸ Select All / Cut / Undo act on the focused SQL editor: each
/// command queues the key press through `ShellApp::take_injected_events`
/// and the runner routes it to the focused widget, so the editor's own
/// selection and clipboard handling answer it.
#[test]
fn db_client_app_edit_menu_cuts_and_undoes_in_the_editor() {
    let app = DbClientApp::new();
    let config = app.config();
    let mut driver = driver_with_shell(app, config, 120, 40);
    let query = "SELECT * FROM users LIMIT 100;";
    assert!(driver.screen_contains(query), "{}", driver.screen());

    let (x, y) = driver.find(query).expect("editor text");
    driver.click(x, y);

    let run_edit_command = |driver: &mut TuiDriver<_>, item: &str| {
        let (ex, ey) = driver.find("Edit").expect("Edit menu title");
        driver.click(ex, ey);
        driver.render();
        let (ix, iy) = driver
            .find(item)
            .unwrap_or_else(|| panic!("Edit dropdown lists {item}:\n{}", driver.screen()));
        driver.click(ix, iy);
        driver.render();
    };

    run_edit_command(&mut driver, "Select All");
    run_edit_command(&mut driver, "Cut");
    assert!(
        !driver.screen_contains(query),
        "Cut must remove the selected query from the editor:\n{}",
        driver.screen()
    );

    run_edit_command(&mut driver, "Undo");
    assert!(
        driver.screen_contains(query),
        "Undo must bring the cut query back:\n{}",
        driver.screen()
    );
}

/// An app that re-queues an injected event from every injected event must
/// not hang the runner: the drain stops after a fixed number of rounds.
#[test]
fn injected_events_that_requeue_themselves_are_bounded() {
    use quadraui::{AppLogic, Backend, Reaction, UiEvent};

    struct Requeues {
        handled: usize,
        queue: Vec<UiEvent>,
    }
    impl AppLogic for Requeues {
        type AreaId = ();
        fn render(&self, _backend: &mut dyn Backend, _area: ()) {}
        fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
            if matches!(event, UiEvent::KeyPressed { .. }) {
                self.handled += 1;
                self.queue.push(event);
            }
            Reaction::Redraw
        }
        fn take_injected_events(&mut self) -> Vec<UiEvent> {
            std::mem::take(&mut self.queue)
        }
    }

    let mut driver = TuiDriver::new(
        Requeues {
            handled: 0,
            queue: Vec::new(),
        },
        40,
        10,
    );
    driver.type_char('a');
    let handled = driver.app().handled;
    assert!(
        (2..=20).contains(&handled),
        "the injected key must be delivered, and the loop must stop: handled {handled}"
    );
}

// ── tui_learner_aids ────────────────────────────────────────────────────

/// `g` shows the pending-keys strip and the which-key popup listing the
/// registered continuations; the second key runs the chord and clears
/// both learner aids again.
#[test]
fn tui_learner_aids_which_key_round_trip() {
    let mut d = TuiDriver::new(LearnerAidsDemo::new(), 80, 20);
    d.render();
    assert!(d.screen_contains("g = go-to prefix"), "hint line missing");
    assert!(
        !d.screen_contains("go to first line"),
        "popup visible before prefix"
    );

    d.type_char('g');
    d.render();
    assert!(
        d.screen_contains("go to first line"),
        "which-key popup missing"
    );
    assert!(d.screen_contains("go to last non-blank"), "{}", d.screen());
    assert!(!d.screen_contains("tx gg"), "kind badge painted");

    d.type_char('_');
    d.render();
    assert!(d.screen_contains("Ran g_: go to last non-blank"));
    assert!(!d.screen_contains("go to first line"), "popup not cleared");
}

/// `Esc` clears a pending prefix without running anything; a second `Esc`
/// with nothing pending exits.
#[test]
fn tui_learner_aids_escape_clears_prefix() {
    let mut d = TuiDriver::new(LearnerAidsDemo::new(), 80, 20);
    d.render();
    d.type_char('g');
    d.render();
    assert!(d.screen_contains("go to first line"));
    d.press_named(NamedKey::Escape);
    d.render();
    assert!(!d.screen_contains("go to first line"));
    assert!(!d.screen_contains("Ran "));
    assert!(!d.exited());
    d.press_named(NamedKey::Escape);
    assert!(d.exited());
}

// ── Cascading style context demo (`tui_cascade_titlebar`) ─────────────────

/// `quadraui::Color` as the ratatui [`quadraui::tui::testing::Color`]
/// `TuiDriver::style_at` reports — the same literal-`Rgb` conversion every
/// other absolute-colour assertion in this file already writes by hand
/// (see the `header_blue`/`58, 58, 58` literals elsewhere here), named
/// once so these tests can compare against a live `Theme` field instead
/// of re-deriving its RGB literal themselves.
fn cascade_titlebar_test_color(color: quadraui::Color) -> quadraui::tui::testing::Color {
    quadraui::tui::testing::Color::Rgb(color.r, color.g, color.b)
}

/// Resting paint: the label and the close button both appear on screen.
#[test]
fn cascade_titlebar_demo_paints_the_mixed_children() {
    let driver = TuiDriver::new(CascadeTitlebarApp::new(), 40, 5);
    let screen = driver.screen();
    assert!(driver.screen_contains("Title"), "{screen}");
    assert!(driver.screen_contains("\u{d7}"), "{screen}");
}

/// The core proof: the label and the button both land on the title bar
/// band's *middle* row (row `1` of its 3-row height), not row `0` —
/// [`cascade_titlebar::CascadeTitlebarApp::style_context`] sets
/// `Align::Center` on the cascading context, and
/// [`quadraui::layout::stack::StackStyle::from_context`] is the only
/// place that value is read before `stack_rects` positions every child.
/// Reverting that `with_align(Align::Center)` call to the omitted
/// (`Stretch`) default would stretch every child across the whole band
/// instead, so this test would then see row `0`, not `1`.
///
/// [`TuiDriver::find`] reports a cell-centre click point, not a cell's
/// top-left corner, so a one-row-tall match on row `1` reports `1.5`
/// (`1.0 + height / 2.0`), not `1.0`.
#[test]
fn cascade_titlebar_demo_centers_the_label_and_button_on_the_cross_axis() {
    let driver = TuiDriver::new(CascadeTitlebarApp::new(), 40, 5);
    let (_, label_y) = driver
        .find("Title")
        .unwrap_or_else(|| panic!("Title should be painted:\n{}", driver.screen()));
    let (_, button_y) = driver
        .find("\u{d7}")
        .unwrap_or_else(|| panic!("close button should be painted:\n{}", driver.screen()));
    assert_eq!(label_y, 1.5, "{}", driver.screen());
    assert_eq!(button_y, 1.5, "{}", driver.screen());
}

/// The decorative `Leaf` swatch paints its own fill inverted from the
/// cascading context's `surface`/`fg` pair (its background is the
/// context's `fg`, `theme.accent_fg`) — and only on the band's centred
/// row, not the blank rows above/below it, the same cross-axis proof as
/// the label/button test above, pinned against a *colour* instead of a
/// glyph so it also exercises `StyleContext::surface`/`StyleContext::fg`
/// (not just `align`) actually reaching a child through
/// [`quadraui::PaintEnv::style_context`].
#[test]
fn cascade_titlebar_demo_leaf_paints_its_inverted_fill_only_on_the_centred_row() {
    let driver = TuiDriver::new(CascadeTitlebarApp::new(), 40, 5);
    let accent_fg = cascade_titlebar_test_color(quadraui::Theme::default().accent_fg);

    let leaf_row1 = driver
        .style_at(8, 1)
        .expect("leaf's own cell should be on screen");
    assert_eq!(leaf_row1.bg, accent_fg, "{}", driver.screen());

    for y in [0_u16, 2] {
        let cell = driver
            .style_at(8, y)
            .unwrap_or_else(|| panic!("band row {y} should be on screen"));
        assert_ne!(
            cell.bg,
            accent_fg,
            "row {y} should stay the title bar's own surface fill, not the \
             leaf's inverted one:\n{}",
            driver.screen()
        );
    }
}

/// `StackStyle::from_context`'s `gap` is the base gap doubled by the
/// context's own `gap_scale: 2.0` — the two columns between the label
/// (cols 1..6) and the leaf (cols 8..11) carry neither child's paint.
#[test]
fn cascade_titlebar_demo_gap_is_doubled_by_the_contexts_gap_scale() {
    let driver = TuiDriver::new(CascadeTitlebarApp::new(), 40, 5);
    let accent_fg = cascade_titlebar_test_color(quadraui::Theme::default().accent_fg);

    for x in [6_u16, 7] {
        let cell = driver
            .style_at(x, 1)
            .unwrap_or_else(|| panic!("gap column {x} should be on screen"));
        assert_ne!(
            cell.bg,
            accent_fg,
            "gap column {x} should not carry the leaf's own inverted fill:\n{}",
            driver.screen()
        );
    }
    let leaf = driver
        .style_at(8, 1)
        .expect("leaf's own cell should be on screen");
    assert_eq!(leaf.bg, accent_fg, "{}", driver.screen());
}

/// Clicking the close button still activates it — the cascading context
/// only changes where children are painted/positioned, not routing.
#[test]
fn cascade_titlebar_demo_click_close_button_toggles_the_status_message() {
    let mut driver = TuiDriver::new(CascadeTitlebarApp::new(), 40, 5);
    driver.set_double_click_folding(false);

    let (x, y) = driver
        .find("\u{d7}")
        .unwrap_or_else(|| panic!("close button should be painted:\n{}", driver.screen()));
    driver.click(x, y);

    assert!(driver.screen_contains("closed"), "{}", driver.screen());
}

// ─── ToolbarSplitDemo: split buttons and a grouped pull-down ────────────────

fn toolbar_split_driver() -> TuiDriver<ToolbarSplitDemo> {
    let mut driver = TuiDriver::new(ToolbarSplitDemo::new(), 80, 8);
    driver.set_double_click_folding(false);
    driver
}

/// The Large Paste stacks its icon over `Paste ▾`; the grouped splits
/// paint their `│▾` chevron, and the grouped pull-down its label and `▾`.
#[test]
fn toolbar_split_paints_every_split_with_a_chevron() {
    let driver = toolbar_split_driver();
    let screen = driver.screen();
    assert!(driver.screen_contains("Paste ▾"), "{screen}");
    assert!(driver.screen_contains("S Sum │▾"), "{screen}");
    assert!(driver.screen_contains("^ Sort │▾"), "{screen}");
    assert!(driver.screen_contains("Find ▾"), "{screen}");
}

/// A split's body runs its action; its chevron requests its menu — the
/// same split, two routed events.
#[test]
fn toolbar_split_body_and_chevron_route_different_events() {
    let mut driver = toolbar_split_driver();
    let sum = driver.find_bounds("S Sum │▾").expect("Sum paints");
    driver.click(sum.x + 2.0, sum.y);
    assert_eq!(
        driver.app().last_message,
        "ran demo:sum",
        "{}",
        driver.screen()
    );
    driver.click(sum.x + sum.width - 1.0, sum.y);
    assert_eq!(
        driver.app().last_message,
        "menu for demo:sum (3 items)",
        "{}",
        driver.screen()
    );
}

/// A Large split's icon row runs Paste; its `Paste ▾` row opens the menu.
#[test]
fn toolbar_split_large_paste_splits_on_its_rows() {
    let mut driver = toolbar_split_driver();
    let label = driver.find_bounds("Paste ▾").expect("Paste paints");
    driver.click(label.x, label.y - 1.0);
    assert_eq!(
        driver.app().last_message,
        "ran demo:paste",
        "{}",
        driver.screen()
    );
    driver.click(label.x, label.y);
    assert_eq!(
        driver.app().last_message,
        "menu for demo:paste (2 items)",
        "{}",
        driver.screen()
    );
}

/// The pull-down inside the Editing group opens its menu.
#[test]
fn toolbar_split_grouped_menu_button_requests_its_menu() {
    let mut driver = toolbar_split_driver();
    let (x, y) = driver.find("Find").expect("Find paints");
    driver.click(x, y);
    assert_eq!(
        driver.app().last_message,
        "menu for demo:find (3 items)",
        "{}",
        driver.screen()
    );
}

// ─── ToolbarComboDemo: Font / Size / Number-format dropdown combos ──────────

fn toolbar_combo_driver() -> TuiDriver<ToolbarComboDemo> {
    let mut driver = TuiDriver::new(ToolbarComboDemo::new(), 80, 16);
    driver.set_double_click_folding(false);
    driver
}

/// Every combo paints as a bracketed `[value ▾]` cell.
#[test]
fn toolbar_combo_paints_bracketed_value_cells() {
    let driver = toolbar_combo_driver();
    let screen = driver.screen();
    assert!(driver.screen_contains("[Calibri"), "{screen}");
    assert!(driver.screen_contains("[11"), "{screen}");
    assert!(driver.screen_contains("[General"), "{screen}");
    assert!(driver.screen_contains(" ▾]"), "{screen}");
}

/// Clicking the Font combo opens its popup list (every font, not only
/// the current one); clicking a row commits it under the combo's id.
#[test]
fn toolbar_combo_pick_from_popup_commits_under_the_item_id() {
    let mut driver = toolbar_combo_driver();
    let (x, y) = driver.find("[Calibri").expect("Font combo paints");
    driver.click(x + 1.0, y);
    assert_eq!(driver.app().last_message, "opened demo:font");
    assert!(driver.screen_contains("Courier New"), "{}", driver.screen());
    assert!(driver.screen_contains("Verdana"), "{}", driver.screen());

    let (gx, gy) = driver.find("Georgia").expect("list row paints");
    driver.click(gx, gy);
    assert_eq!(
        driver.app().last_message,
        "demo:font = Georgia",
        "{}",
        driver.screen()
    );
    assert_eq!(driver.app().value("demo:font"), "Georgia");
    assert!(driver.screen_contains("[Georgia"), "{}", driver.screen());
    assert!(!driver.screen_contains("Verdana"), "{}", driver.screen());
}

/// Typing into the editable Size combo reports each edit and Enter
/// commits the typed value — one not in the list.
#[test]
fn toolbar_combo_typed_size_commits_under_the_item_id() {
    let mut driver = toolbar_combo_driver();
    let (x, y) = driver.find("[11").expect("Size combo paints");
    driver.click(x + 1.0, y);
    assert_eq!(driver.app().last_message, "opened demo:size");
    driver.press_named(NamedKey::Backspace);
    driver.press_named(NamedKey::Backspace);
    driver.type_char('1');
    assert_eq!(driver.app().last_message, "typing demo:size = 1");
    driver.type_char('3');
    assert_eq!(driver.app().last_message, "typing demo:size = 13");
    assert!(driver.screen_contains("[13"), "{}", driver.screen());
    driver.press_named(NamedKey::Enter);
    assert_eq!(driver.app().last_message, "demo:size = 13");
    assert_eq!(driver.app().value("demo:size"), "13");
}

/// The keyboard walks an open list: Down moves the highlight, Enter
/// commits the highlighted row, and Escape cancels a reopened list.
#[test]
fn toolbar_combo_keyboard_highlight_and_cancel() {
    let mut driver = toolbar_combo_driver();
    let (x, y) = driver.find("[General").expect("Format combo paints");
    driver.click(x + 1.0, y);
    driver.press_named(NamedKey::Down);
    assert_eq!(driver.app().last_message, "highlight demo:format row 1");
    driver.press_named(NamedKey::Enter);
    assert_eq!(driver.app().last_message, "demo:format = Number");

    let (x, y) = driver.find("[Number").expect("Format combo repaints");
    driver.click(x + 1.0, y);
    assert_eq!(driver.app().last_message, "opened demo:format");
    driver.press_named(NamedKey::Escape);
    assert_eq!(driver.app().last_message, "closed demo:format");
    assert_eq!(driver.app().value("demo:format"), "Number");
    assert!(!driver.screen_contains("Currency"), "{}", driver.screen());
}

// ─── ToolbarStackDemo: stacked small-button columns in a ribbon Group ───────

/// The demo's toolbar layout, resolved by the driver's own backend at the
/// rect the demo paints it into — the same layout its click handler
/// hit-tests against.
fn toolbar_stack_layout(
    driver: &TuiDriver<ToolbarStackDemo>,
) -> (quadraui::Rect, quadraui::primitives::toolbar::ToolbarLayout) {
    use quadraui::DrawsPrimitives;
    let backend = driver.backend();
    let rect = ToolbarStackDemo::toolbar_rect(backend);
    let layout = backend.layout_primitive(rect, &driver.app().toolbar());
    (rect, layout.layout)
}

/// The absolute bounds of the group child whose action id is `id`.
fn toolbar_stack_child(driver: &TuiDriver<ToolbarStackDemo>, id: &str) -> quadraui::Rect {
    let (rect, layout) = toolbar_stack_layout(driver);
    let child = layout
        .visible_items
        .iter()
        .flat_map(|vis| vis.group_children.iter())
        .find(|c| c.action_id.as_ref().map(|a| a.as_str()) == Some(id))
        .unwrap_or_else(|| panic!("{id} has a group-child entry:\n{}", driver.screen()));
    quadraui::Rect::new(
        rect.x + child.bounds.x,
        rect.y + child.bounds.y,
        child.bounds.width,
        child.bounds.height,
    )
}

fn toolbar_stack_status(driver: &TuiDriver<ToolbarStackDemo>) -> String {
    driver
        .screen()
        .lines()
        .last()
        .unwrap_or_default()
        .to_string()
}

/// Cut / Copy / Painter stack in one column beside the `Large` Paste,
/// one row each, and the three rows together are exactly the Paste
/// button's height — top edge to bottom edge.
#[test]
fn toolbar_stack_three_small_buttons_match_the_large_paste_height() {
    let driver = TuiDriver::new(ToolbarStackDemo::new(), 80, 10);
    let paste = toolbar_stack_child(&driver, "demo:paste");
    let cut = toolbar_stack_child(&driver, "demo:cut");
    let copy = toolbar_stack_child(&driver, "demo:copy");
    let painter = toolbar_stack_child(&driver, "demo:painter");
    let screen = driver.screen();

    assert!(cut.x > paste.x, "the stack sits right of Paste:\n{screen}");
    assert_eq!(cut.x, copy.x, "one column:\n{screen}");
    assert_eq!(copy.x, painter.x, "one column:\n{screen}");
    assert_eq!(cut.y, paste.y, "the stack starts on Paste's top row");
    assert_eq!(copy.y, cut.y + cut.height, "Copy sits right under Cut");
    assert_eq!(painter.y, copy.y + copy.height, "Painter right under Copy");
    assert_eq!(
        cut.height + copy.height + painter.height,
        paste.height,
        "three stacked rows span the Large button's height:\n{screen}"
    );
    assert_eq!(paste.height, 3.0, "one row per stacked button");

    // And the painted labels land on those three distinct rows.
    let row = |label: &str| {
        driver
            .find_bounds(label)
            .unwrap_or_else(|| panic!("{label} painted:\n{screen}"))
            .y
    };
    assert_eq!(row("Cut"), cut.y);
    assert_eq!(row("Copy"), copy.y);
    assert_eq!(row("Painter"), painter.y);
    assert!(
        row("Clipboard") >= paste.y + paste.height,
        "the caption paints below the stack:\n{screen}"
    );
}

/// Every inner button — Paste, each stacked clipboard button, each
/// button of the two-row Font block — hit-tests to its own id.
#[test]
fn toolbar_stack_each_inner_button_fires_by_its_own_id() {
    for id in [
        "demo:paste",
        "demo:cut",
        "demo:copy",
        "demo:painter",
        "demo:bold",
        "demo:italic",
        "demo:underline",
        "demo:strike",
    ] {
        let mut driver = TuiDriver::new(ToolbarStackDemo::new(), 80, 10);
        let b = toolbar_stack_child(&driver, id);
        driver.click(b.x + b.width / 2.0, b.y + b.height / 2.0);
        let status = toolbar_stack_status(&driver);
        assert!(
            status.contains(&format!("fired {id} ")),
            "a click inside {id}'s own row fires it: {status:?}\n{}",
            driver.screen()
        );
    }
}

/// A two-row Stack of four fills column-major: Bold over Italic, then
/// Underline over Strike in the next column.
#[test]
fn toolbar_stack_two_row_block_fills_column_major() {
    let driver = TuiDriver::new(ToolbarStackDemo::new(), 80, 10);
    let bold = toolbar_stack_child(&driver, "demo:bold");
    let italic = toolbar_stack_child(&driver, "demo:italic");
    let underline = toolbar_stack_child(&driver, "demo:underline");
    let strike = toolbar_stack_child(&driver, "demo:strike");
    let screen = driver.screen();
    assert_eq!(bold.x, italic.x, "first column:\n{screen}");
    assert_eq!(underline.x, strike.x, "second column:\n{screen}");
    assert!(underline.x > bold.x, "second column right of the first");
    assert_eq!(bold.y, underline.y, "top row:\n{screen}");
    assert_eq!(italic.y, strike.y, "bottom row:\n{screen}");
    assert_eq!(italic.y, bold.y + bold.height, "Italic right under Bold");
}

/// Right walks keyboard focus through the group children column-major —
/// Paste, then Cut, Copy, Painter down the stack, then the Font block's
/// first column before its second — and paints the focused stacked
/// button's own row, not its neighbours'; Enter fires it.
#[test]
fn toolbar_stack_focus_order_is_column_major_and_enter_fires() {
    let mut driver = TuiDriver::new(ToolbarStackDemo::new(), 80, 10);
    let cut_bg = {
        let (x, y) = driver.find("Cut").expect("Cut painted");
        driver.style_at(x as u16, y as u16).expect("cell").bg
    };
    for id in [
        "demo:paste",
        "demo:cut",
        "demo:copy",
        "demo:painter",
        "demo:bold",
        "demo:italic",
        "demo:underline",
        "demo:strike",
    ] {
        driver.press_named(NamedKey::Right);
        let status = toolbar_stack_status(&driver);
        assert!(
            status.contains(&format!("focus {id} ")),
            "next stop is {id}: {status:?}"
        );
        if id == "demo:copy" {
            let (x, y) = driver.find("Copy").expect("Copy painted");
            let copy_bg = driver.style_at(x as u16, y as u16).expect("cell").bg;
            let (cx, cy) = driver.find("Cut").expect("Cut painted");
            let cut_now = driver.style_at(cx as u16, cy as u16).expect("cell").bg;
            assert_ne!(copy_bg, cut_bg, "the focused Copy row paints focused");
            assert_eq!(cut_now, cut_bg, "Cut above it keeps its resting fill");
        }
    }
    driver.press_named(NamedKey::Left);
    driver.press_named(NamedKey::Enter);
    let status = toolbar_stack_status(&driver);
    assert!(
        status.contains("fired demo:underline "),
        "Enter fires the focused child: {status:?}"
    );
}

/// Narrower than the full ribbon, the groups walk the degrade ladder:
/// icon-only first (labels drop, the stack keeps its three rows), then
/// flat — the stacked buttons splice into the bar as one row of plain
/// buttons, each as tall as the bar.
#[test]
fn toolbar_stack_degrades_icon_only_then_flat() {
    let driver = TuiDriver::new(ToolbarStackDemo::new(), 30, 10);
    let screen = driver.screen();
    assert!(
        !driver.screen_contains("Cut"),
        "icon-only drops labels:\n{screen}"
    );
    let cut = toolbar_stack_child(&driver, "demo:cut");
    let copy = toolbar_stack_child(&driver, "demo:copy");
    assert_eq!(
        cut.x, copy.x,
        "icon-only keeps the stack's column:\n{screen}"
    );
    assert!(copy.y > cut.y, "and its rows:\n{screen}");

    let driver = TuiDriver::new(ToolbarStackDemo::new(), 20, 10);
    let screen = driver.screen();
    let (rect, layout) = toolbar_stack_layout(&driver);
    let flat_cut = layout
        .visible_items
        .iter()
        .find(|v| v.action_id.as_ref().map(|a| a.as_str()) == Some("demo:cut"))
        .unwrap_or_else(|| panic!("flat tier makes Cut a top-level item:\n{screen}"));
    assert_eq!(
        flat_cut.bounds.height, rect.height,
        "full bar height when flat"
    );
    assert_eq!(
        driver.find_bounds("Cut").map(|b| b.y),
        driver.find_bounds("#").map(|b| b.y),
        "flat Cut paints on the bar's first row, beside Paste:\n{screen}"
    );
}

// ── `RowActionTree` per-row buttons (`tui_tree_row_actions`) ──────────────

/// On startup (default `OnHover` visibility, no hover or selection yet)
/// no row's pin action paints. Hovering a row reveals its own pin
/// button and no other row's; clicking it fires `RowAction`, flips that
/// row's pinned state and leaves selection untouched.
#[test]
fn tree_row_actions_demo_shows_a_row_s_action_only_once_hovered() {
    let mut driver = TuiDriver::new(TreeRowActionsDemo::new(), 40, 10);
    let screen = driver.screen();
    assert!(
        !screen.contains("PIN"),
        "no row is hovered or selected yet, so no pin button paints:\n{screen}"
    );

    let (_, main_y) = driver.find("main.rs").expect("main.rs visible");
    driver.mouse_move(5.0, main_y);
    assert!(
        driver.screen_contains("PIN"),
        "hovering main.rs reveals its pin button"
    );
    let (_, lib_y) = driver.find("lib.rs").expect("lib.rs visible");
    assert!(
        !driver
            .styled_row(lib_y as u16)
            .iter()
            .map(|(c, _)| *c)
            .collect::<String>()
            .contains("PIN"),
        "lib.rs is not hovered, so its pin button stays hidden"
    );

    let (pin_x, pin_y) = driver.find("PIN").expect("main.rs's pin button painted");
    assert_eq!(pin_y, main_y, "the pin button paints on main.rs's row");
    driver.click(pin_x, pin_y);

    assert!(
        driver.app().is_pinned(0),
        "clicking the pin button pins main.rs"
    );
    assert!(!driver.app().is_pinned(1), "no other row was touched");
}

/// Two left presses on the same row's pin button inside the runtime's
/// double-click window: the first arrives as `MouseDown`, the second as
/// the synthesised `DoubleClick` — `TuiDriver::double_click` reproduces
/// exactly that second-press delivery with no wall-clock dependence. Both
/// must report `RowAction` (pin, then unpin), and neither selects the row;
/// `widget_contract_tree.rs`'s
/// `double_clicking_an_action_is_not_a_row_double_click` covers the
/// row-double-click/activation half, which this demo's own event log
/// can't distinguish from "ignored".
#[test]
fn tree_row_actions_demo_double_click_on_action_reports_two_row_actions() {
    let mut driver = TuiDriver::new(TreeRowActionsDemo::new(), 40, 10);
    let (_, main_y) = driver.find("main.rs").expect("main.rs visible");
    driver.mouse_move(5.0, main_y);
    let (pin_x, pin_y) = driver.find("PIN").expect("main.rs's pin button painted");

    driver.click(pin_x, pin_y);
    assert!(driver.app().is_pinned(0), "the first press pins main.rs");

    driver.double_click(pin_x, pin_y);
    assert!(
        !driver.app().is_pinned(0),
        "the folded second press still reports RowAction and unpins main.rs, \
         rather than being swallowed as a row double-click"
    );
    assert_eq!(
        driver.app().selected(),
        None,
        "neither press on the action button selected or activated the row"
    );
}

/// `v` switches every row's action to `Always`-shown, painting every
/// row's pin button with no hover or selection needed.
#[test]
fn tree_row_actions_demo_v_shows_every_row_s_action() {
    let mut driver = TuiDriver::new(TreeRowActionsDemo::new(), 40, 10);
    driver.type_char('v');
    assert!(driver.app().always_shown());
    for label in ["main.rs", "lib.rs", "types.rs", "Cargo.toml", "README.md"] {
        let (_, y) = driver
            .find(label)
            .unwrap_or_else(|| panic!("{label} visible"));
        assert!(
            driver
                .styled_row(y as u16)
                .iter()
                .map(|(c, _)| *c)
                .collect::<String>()
                .contains("PIN"),
            "{label}'s row shows its pin button with Always visibility"
        );
    }
}

/// A label exactly as wide as its row has no room to spare for an
/// `OnHover` action's column — it paints in full only while that column
/// isn't reserved (unhovered), and truncates the moment hovering reserves
/// it. An `Always` action's row truncates either way.
#[test]
fn tree_row_actions_demo_on_hover_action_reclaims_its_column_unhovered() {
    // `Cargo.toml` (10 cells) plus the row's 2-cell indent exactly fills a
    // 12-column tree area, leaving no room for the `OnHover` pin button's
    // 3-cell "PIN" fallback — the label only fits unhovered, once the
    // button's column isn't reserved.
    let mut driver = TuiDriver::new(TreeRowActionsDemo::new(), 12, 10);
    assert!(
        driver.screen_contains("Cargo.toml"),
        "unhovered, the label fills the row with no action column reserved:\n{}",
        driver.screen()
    );

    let (_, y) = driver.find("Cargo.toml").expect("Cargo.toml visible");
    driver.mouse_move(5.0, y);
    assert!(
        !driver.screen_contains("Cargo.toml"),
        "hovering reserves the pin button's column and truncates the label:\n{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("PIN"),
        "the pin button paints once its row is hovered:\n{}",
        driver.screen()
    );

    // `Always` visibility reserves the action's column — and truncates
    // the same label — whether or not the row is hovered.
    let mut always = TuiDriver::new(TreeRowActionsDemo::new(), 12, 10);
    always.type_char('v');
    assert!(
        !always.screen_contains("Cargo.toml"),
        "an `Always` action truncates the label even unhovered:\n{}",
        always.screen()
    );
}
