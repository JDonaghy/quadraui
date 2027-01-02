//! Core smoke tests for the GTK example-driver harness — the GTK twin of
//! `tests/tui_example_driver.rs`. Each test instantiates the *same*
//! backend-agnostic `AppLogic` impl the corresponding `gtk_*` example runs,
//! scripts real [`quadraui::UiEvent`]s through it via [`GtkDriver`], and
//! asserts on the rendered surface — no display, no `gtk::init`, no window.
//!
//! Coverage grows incrementally per behaviour-changing issue, same as the TUI
//! suite. `PipelineApp` is the one already used as the reference example in
//! `docs/TESTING.md`'s cross-backend sample code, so it doubles as the parity
//! test's subject in `tests/cross_backend_parity.rs`.
#![cfg(feature = "gtk")]

use quadraui::gtk::testing::{driver_with_shell, GtkDriver};
use quadraui::testing::ConformanceDriver;
use quadraui::{Key, Modifiers, MouseButton, NamedKey, Point, Reaction, Theme, UiEvent, WidgetId};

#[path = "../examples/common/pipeline_app.rs"]
mod pipeline_app;
use pipeline_app::PipelineApp;

#[path = "../examples/common/appshell_demo.rs"]
mod appshell_demo;
use appshell_demo::AppShellDemo;

#[path = "../examples/common/data_table_app.rs"]
mod data_table_app;
use data_table_app::DataTableApp;

#[path = "../examples/common/toolbar_app.rs"]
mod toolbar_app;
use toolbar_app::ToolbarApp;

#[path = "../examples/common/toolbar_button_size_demo.rs"]
mod toolbar_button_size_demo;
use toolbar_button_size_demo::ToolbarButtonSizeDemo;

#[path = "../examples/common/toolbar_combo_demo.rs"]
mod toolbar_combo_demo;
use toolbar_combo_demo::ToolbarComboDemo;

#[path = "../examples/common/toolbar_stack_demo.rs"]
mod toolbar_stack_demo;
use toolbar_stack_demo::ToolbarStackDemo;

#[path = "../examples/common/shell_app.rs"]
mod shell_app;
use shell_app::ShellApp;

#[path = "../examples/common/menu_bar_app.rs"]
mod menu_bar_app;
use menu_bar_app::MenuBarApp;

#[path = "../examples/common/workspace_demo.rs"]
#[allow(dead_code)]
mod workspace_demo;
use workspace_demo::WorkspaceDemo;

#[path = "../examples/common/split_app.rs"]
mod split_app;
use split_app::SplitApp;

#[path = "../examples/common/sidebar_panel_body_demo.rs"]
mod sidebar_panel_body_demo;
use sidebar_panel_body_demo::SidebarPanelBodyDemo;

#[path = "../examples/common/context_menu_style_demo.rs"]
mod context_menu_style_demo;
use context_menu_style_demo::ContextMenuStyleDemo;

#[path = "../examples/common/submenu_app.rs"]
mod submenu_app;
use submenu_app::SubmenuApp;

#[path = "../examples/common/scroll_view_demo.rs"]
mod scroll_view_demo;
use scroll_view_demo::ScrollViewDemo;

#[path = "../examples/common/form_scroll.rs"]
mod form_scroll;
use form_scroll::FormScrollApp;

#[path = "../examples/common/canvas_app.rs"]
mod canvas_app;
use canvas_app::CanvasApp;

#[path = "../examples/common/canvas_shapes_app.rs"]
mod canvas_shapes_app;
use canvas_shapes_app::CanvasShapesApp;

#[path = "../examples/common/chat_demo.rs"]
mod chat_demo;
use chat_demo::ChatDemo;

// `TreeRowActionsDemo::selected` is read only by `tui_example_driver.rs`'s
// own `#[path]` include of this same source — `examples/common/mod.rs`'s
// blanket `#![allow(dead_code)]` doesn't reach this file's `#[path]`
// include, so opt out locally (same as `chart_app` above).
#[path = "../examples/common/tree_row_actions_demo.rs"]
#[allow(dead_code)]
mod tree_row_actions_demo;
use tree_row_actions_demo::TreeRowActionsDemo;

// Pixel canvas — big enough for five stage boxes + arrow connectors + the
// bottom status bar at GTK's native (pixel, not cell) scale.
const W: i32 = 800;
const H: i32 = 480;

/// Antialiasing at a shape's edge (or a shared boundary between two
/// independently-rasterized fills) can land a blend fraction a shade of a
/// channel apart from the mathematically-exact expectation — the same
/// tolerance-based comparison `data_table_wide_middle_column_...`'s local
/// `close` helper already established for this file. Promoted to a
/// module-level helper here since the Canvas v2 op tests below need it
/// across several functions, not just one.
fn colors_close(a: (u8, u8, u8), b: (u8, u8, u8), tol: i32) -> bool {
    (a.0 as i32 - b.0 as i32).abs() <= tol
        && (a.1 as i32 - b.1 as i32).abs() <= tol
        && (a.2 as i32 - b.2 as i32).abs() <= tol
}

// ─── PipelineApp: mouse + keyboard + reset ──────────────────────────────────

#[test]
fn pipeline_initial_screen_paints_stages_and_hint() {
    let driver = GtkDriver::new(PipelineApp::new(), W, H);
    assert!(
        driver.screen_contains("Checkout"),
        "stage label should be painted"
    );
    assert!(
        driver.screen_contains("Deploy"),
        "stage label should be painted"
    );
    assert!(
        driver.screen_contains("Enter"),
        "status bar hint should be painted"
    );
}

#[test]
fn pipeline_pressing_q_exits() {
    let mut driver = GtkDriver::new(PipelineApp::new(), W, H);
    assert!(!driver.exited());
    driver.type_char('q');
    assert!(driver.exited(), "'q' should make the app exit");
}

#[test]
fn pipeline_pressing_r_resets_status_message() {
    let mut driver = GtkDriver::new(PipelineApp::new(), W, H);
    driver.press_named(NamedKey::Right);
    driver.type_char('r');
    assert!(
        driver.screen_contains("Reset"),
        "after 'r' the status bar should read Reset"
    );
}

#[test]
fn pipeline_clicking_a_stage_action_routes_the_click() {
    // A click round-trips paint -> hit_test -> handle -> state -> re-render,
    // with NO hardcoded coordinates: `find` locates the painted "Go"
    // (Deploy/stage-3) action button from the same (text, bounds) map GD-2
    // added, extended to the pipeline view in this issue (GD-3).
    let mut driver = GtkDriver::new(PipelineApp::new(), W, H);
    assert!(
        !driver.screen_contains("stage 3"),
        "status bar should not yet mention stage 3"
    );

    let (x, y) = driver
        .find("Go")
        .expect("Go action button should be painted with locatable bounds");
    let reaction = driver.click(x, y);

    assert_eq!(reaction, Reaction::Redraw, "click should trigger a redraw");
    // PipelineApp writes "Action on stage 3: Deploy" (action) or
    // "Selected stage 3: Deploy" (body) -- both name stage 3.
    assert!(
        driver.screen_contains("stage 3"),
        "clicking the Deploy action should update the status to mention stage 3"
    );
}

// ─── AppShellDemo: `driver_with_shell` (ShellApp) coverage ──────────────────
//
// `AppShellDemo` implements `ShellApp` (not `AppLogic` directly) and is
// driven by `gtk::shell_runner::run_with_shell` in production.
// `driver_with_shell` builds the identical `ShellAdapter` stack — through
// the same `gtk::shell_runner::build_shell_adapter` factory `run_with_shell`
// calls — then scripts events through it headlessly.

// Pixel canvas sized for the shell chrome (activity bar + sidebar + main
// content), distinct from the pipeline canvas above.
const SHELL_W: i32 = 800;
const SHELL_H: i32 = 480;

/// The initial frame paints real shell chrome — the sidebar header for the
/// default-active panel and the app's own content — asserted via
/// `find_bounds`/`painted_texts` (real painted geometry), not just "it did
/// not panic".
#[test]
fn appshell_demo_renders_shell_chrome_via_driver_with_shell() {
    let config = AppShellDemo::config();
    let driver = driver_with_shell(AppShellDemo::new(), config, SHELL_W, SHELL_H);

    let bounds = driver
        .find_bounds("EXPLORER")
        .expect("sidebar header for the default-active panel should be painted");
    assert!(
        bounds.width > 0.0 && bounds.height > 0.0,
        "sidebar header bounds should be non-empty: {bounds:?}"
    );
    assert!(
        driver
            .painted_texts()
            .iter()
            .any(|t| t.contains("Tab=focus bar")),
        "main content hint should be painted: {:?}",
        driver.painted_texts()
    );
}

/// The sidebar/editor resize divider must be painted as a solid fill with no
/// gaps between rows. Sample pixel colors down the divider's registered zone
/// (real geometry, not a hardcoded coordinate) and assert they're all
/// identical.
#[test]
fn appshell_demo_resize_divider_is_solid_with_no_gaps() {
    let config = AppShellDemo::config();
    let mut driver = driver_with_shell(AppShellDemo::new(), config, SHELL_W, SHELL_H);

    let divider = driver
        .inventory()
        .zones()
        .iter()
        .find(|z| z.id == WidgetId::new("app-shell:divider"))
        .expect("ShellView::render should register the divider's chrome zone")
        .bounds;
    assert!(
        divider.height > 8.0,
        "divider should span most of the shell height, got {divider:?}"
    );

    let x = (divider.x + divider.width / 2.0).round() as i32;
    let top = divider.y.round() as i32 + 1;
    let bottom = (divider.y + divider.height).round() as i32 - 1;

    let mut colors = std::collections::HashSet::new();
    let mut y = top;
    while y < bottom {
        colors.insert(driver.pixel(x, y));
        y += 2;
    }

    assert_eq!(
        colors.len(),
        1,
        "divider must be one solid color top to bottom (a dashed divider \
         samples more than one color across its height); sampled: {colors:?}"
    );
}

/// `Tab` focuses the activity bar, `j` `j` moves the keyboard cursor down
/// two items (explorer → search → git), and `Enter` activates the
/// selection — switching the *real* `ShellView` panel, visible as the
/// sidebar header flipping from "EXPLORER" to "SOURCE CONTROL".
///
/// This is the acceptance criterion that the GTK test path and the live
/// `gtk::run` path build the adapter through the same function: the
/// ActivityBar keyboard-focus intercept lives in `gtk::run::dispatch_event`
/// (shared by `GtkDriver::dispatch`) and reads `ShellAdapter` state built by
/// `build_shell_adapter` — if `driver_with_shell` constructed that adapter
/// differently than `run_with_shell` does, this round trip would desync
/// exactly the way vimcode's Ctrl+B bug did for the sidebar toggle.
#[test]
fn appshell_demo_tab_focus_then_jj_enter_switches_panel() {
    let config = AppShellDemo::config();
    let mut driver = driver_with_shell(AppShellDemo::new(), config, SHELL_W, SHELL_H);

    assert!(
        driver.find_bounds("EXPLORER").is_some(),
        "starts on the default (index 0) Explorer panel"
    );

    let reaction = driver.press_named(NamedKey::Tab);
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "Tab should request activity-bar keyboard focus and redraw"
    );
    assert!(
        driver.screen_contains("Activity bar focused"),
        "focusing the bar should update the status hint: {:?}",
        driver.painted_texts()
    );

    // Cursor starts at index 0 (explorer). Two `j` presses move it to
    // index 2 (git) — 3 top panels, cursor saturates instead of wrapping.
    for _ in 0..2 {
        let reaction = driver.type_char('j');
        assert_eq!(
            reaction,
            Reaction::Redraw,
            "'j' while focused must be intercepted as ActivityBar nav, not fall through"
        );
    }

    let reaction = driver.press_named(NamedKey::Enter);
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "Enter should activate the selected item and redraw"
    );

    let bounds = driver
        .find_bounds("SOURCE CONTROL")
        .expect("sidebar header must switch to the git panel's real title");
    assert!(bounds.width > 0.0 && bounds.height > 0.0);
    assert!(
        driver.find_bounds("EXPLORER").is_none(),
        "the stale Explorer header must not still be painted"
    );
    assert!(
        driver.screen_contains("Panel: panel:git"),
        "on_shell_event_ctx(PanelChanged) must fire for a keyboard-driven switch, \
         mirroring the TUI path: {:?}",
        driver.painted_texts()
    );
}

/// A bottom item (the Settings gear) can own the sidebar header once its
/// `BottomItemClicked` handler calls `show_panel`. Mirrors
/// `tests/tui_example_driver.rs`'s
/// `appshell_demo_bottom_item_show_panel_retitles_sidebar_header`.
#[test]
fn appshell_demo_bottom_item_show_panel_retitles_sidebar_header() {
    let config = AppShellDemo::config();
    let mut driver = driver_with_shell(AppShellDemo::new(), config, SHELL_W, SHELL_H);

    assert!(
        driver.find_bounds("EXPLORER").is_some(),
        "starts on the default (index 0) Explorer panel"
    );

    // Tab focuses the activity bar; three `j`s move the keyboard cursor
    // from Explorer (index 0) past Search/Git (1, 2) to the Settings
    // bottom item (combined index 3 — the first item past the 3 top
    // panels), same cursor arithmetic as
    // `appshell_demo_tab_focus_then_jj_enter_switches_panel`'s git case.
    driver.press_named(NamedKey::Tab);
    for _ in 0..3 {
        let reaction = driver.type_char('j');
        assert_eq!(
            reaction,
            Reaction::Redraw,
            "'j' while focused must be intercepted as ActivityBar nav"
        );
    }
    let reaction = driver.press_named(NamedKey::Enter);
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "activating the Settings bottom item must redraw"
    );

    let bounds = driver
        .find_bounds("Settings")
        .expect("sidebar header must retitle to the bottom item that now owns it");
    assert!(bounds.width > 0.0 && bounds.height > 0.0);
    assert!(
        driver.find_bounds("EXPLORER").is_none(),
        "the stale Explorer header must not still be painted once Settings owns the sidebar"
    );
    assert!(
        driver.screen_contains("Bottom: panel:settings"),
        "on_shell_event_ctx(BottomItemClicked) must still fire as before: {:?}",
        driver.painted_texts()
    );

    // Now navigate back to a top panel through
    // the real keyboard activity-bar path (not `show_panel` directly) and
    // confirm the header reclaims from Settings. Before the fix,
    // `handle_activity_click`'s top-panel arm never cleared
    // `sidebar_bottom_owner`, so the header stayed stuck on "Settings"
    // forever after this point.
    //
    // Activating an item turns keyboard focus back off
    // (`ShellAdapter::handle`'s `"l" | "Enter" | ...` arm), so `Tab` is
    // needed to refocus the bar — which also resets the cursor to combined
    // index 0 (Explorer, `ShellAdapter::handle`'s
    // `take_activity_focus_requested()` block). `active_panel` was never
    // moved away from Explorer (only `show_panel` touched Settings), so
    // this also exercises the second symptom from the review: reclaiming
    // the *same* `active_panel` index that was active before the bottom
    // item took over must switch the header back to it, not hit the
    // toggle-hide branch and hide the sidebar.
    let reaction = driver.press_named(NamedKey::Tab);
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "Tab should request activity-bar keyboard focus and redraw"
    );
    let reaction = driver.press_named(NamedKey::Enter);
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "activating Explorer from the activity bar must redraw"
    );

    let bounds = driver
        .find_bounds("EXPLORER")
        .expect("sidebar header must reclaim from the Settings bottom item");
    assert!(bounds.width > 0.0 && bounds.height > 0.0);
    assert!(
        driver.find_bounds("Settings").is_none(),
        "the stale Settings header must not still be painted once Explorer \
         reclaims the sidebar: {:?}",
        driver.painted_texts()
    );
    assert!(
        driver.screen_contains("Panel: panel:explorer"),
        "on_shell_event_ctx(PanelChanged) must fire for the reclaiming switch, \
         not a SidebarHidden event: {:?}",
        driver.painted_texts()
    );
}

/// `ctx.shell_mut()` reaches the real `ShellView` instance `ShellAdapter`
/// renders, so `Ctrl+B` hides/shows the sidebar `driver_with_shell` actually
/// painted — not a shadow copy. Mirrors `tests/tui_example_driver.rs`'s
/// `appshell_demo_ctrl_b_toggles_the_real_rendered_sidebar`.
#[test]
fn appshell_demo_ctrl_b_toggles_the_real_rendered_sidebar() {
    let config = AppShellDemo::config();
    let mut driver = driver_with_shell(AppShellDemo::new(), config, SHELL_W, SHELL_H);

    assert!(
        driver.find_bounds("(sidebar content here)").is_some(),
        "sidebar should be visible on the initial screen"
    );

    let reaction = driver.ctrl_char('b');
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "Ctrl+B toggling the real ShellView must redraw"
    );
    assert!(
        driver.find_bounds("(sidebar content here)").is_none(),
        "Ctrl+B must hide the sidebar that ShellAdapter actually renders, not a shadow copy"
    );
    assert!(
        driver.screen_contains("Sidebar hidden (Ctrl+B via ctx.shell_mut())"),
        "status line should confirm the toggle went through ctx.shell_mut()"
    );

    let reaction = driver.ctrl_char('b');
    assert_eq!(reaction, Reaction::Redraw);
    assert!(
        driver.find_bounds("(sidebar content here)").is_some(),
        "a second Ctrl+B should show the sidebar again"
    );
    assert!(
        driver.screen_contains("Sidebar shown (Ctrl+B via ctx.shell_mut())"),
        "status line should confirm the second toggle"
    );
}

// ─── DataTableApp: body clipping, separators, resize direction ─────────────
//
// `DataTableApp` had zero GTK coverage before this issue. Pixel canvas big
// enough (900x600) for all 20 pod rows + header + the 2-row footer band +
// status bar at once, at GTK's default 8px char / 16px line metrics
// (`min_total_width = 80 * char_width` = 640px), with no scrolling.

const DT_W: i32 = 900;
const DT_H: i32 = 600;

/// The "Status" column (index 1, a *middle* column) holds a value far wider
/// than its resolved share. The painted-text map proves the same thing through
/// the real app — a corrupted/merged cell would show up as a missing or
/// mangled `painted_texts()` entry, not just a pixel discrepancy.
#[test]
fn data_table_wide_middle_column_leaves_neighbours_intact_in_painted_texts() {
    let driver = GtkDriver::new(DataTableApp::new(), DT_W, DT_H);
    assert!(
        driver.screen_contains("grafana"),
        "wide-status pod row should be painted: {:?}",
        driver.painted_texts()
    );
    // The over-long Status value paints as one entry: a prefix of the
    // full value, ellipsis-truncated to its own column, ending before the
    // next column's cell starts.
    const FULL_STATUS: &str =
        "CrashLoopBackOff: ImagePullBackOff waiting for registry retry backoff window";
    let texts = driver.painted_texts();
    let status = texts
        .iter()
        .find(|t| t.starts_with("CrashLoopBackOff"))
        .unwrap_or_else(|| panic!("the wide Status cell should be painted: {texts:?}"));
    let kept = status
        .strip_suffix('…')
        .unwrap_or_else(|| panic!("the wide Status cell is ellipsis-truncated: {status:?}"))
        .trim_end();
    assert!(
        FULL_STATUS.starts_with(kept) && kept.len() < FULL_STATUS.len(),
        "the truncated Status cell is a prefix of the full value: {status:?}"
    );
    let status_bounds = driver.find_bounds(status).expect("Status cell bounds");
    let age_bounds = driver.find_bounds("1h").expect("Age cell bounds");
    assert!(
        status_bounds.x + status_bounds.width <= age_bounds.x,
        "the Status cell {status_bounds:?} ends before the Age cell {age_bounds:?} starts"
    );
    assert!(
        driver.find_bounds("1h").is_some(),
        "Age cell for the wide-status row should be painted as its own intact entry: {:?}",
        driver.painted_texts()
    );
    assert!(
        driver.find_bounds("14").is_some(),
        "Restarts cell for the wide-status row should be painted as its own intact entry: {:?}",
        driver.painted_texts()
    );
}

/// `'r'` cycles `DataTable::row_height` to a denser override and `'p'`
/// cycles `DataTable::cell_padding_x` on — both real pixel effects on
/// GTK, unlike TUI's cell-grid no-op for the former.
#[test]
fn data_table_r_and_p_keys_shrink_row_pitch_and_pad_header_text() {
    let mut driver = GtkDriver::new(DataTableApp::new(), DT_W, DT_H);
    let before = driver.app().table_layout(driver.backend());
    let before_name = driver
        .find_bounds("Name")
        .expect("header title before any toggle");

    driver.type_char('r');
    let after_r = driver.app().table_layout(driver.backend());
    assert!(
        after_r.row_height < before.row_height,
        "'r' first cycles to a denser row_height override: {} -> {}",
        before.row_height,
        after_r.row_height
    );

    driver.type_char('p');
    let after_p_name = driver.find_bounds("Name").expect("header title after 'p'");
    assert!(
        after_p_name.x > before_name.x,
        "'p' pads the header title away from the column's left edge: \
         {before_name:?} -> {after_p_name:?}"
    );
}

/// Body rows must draw separators at the same x coordinate as the header.
#[test]
fn data_table_body_rows_draw_separators_at_same_x_as_header() {
    let mut driver = GtkDriver::new(DataTableApp::new(), DT_W, DT_H);
    let layout = driver.app().table_layout(driver.backend());
    assert!(
        layout.columns.len() > 1,
        "sanity: table should have more than one column"
    );

    // Header reference scanline: the band between the bottom of the
    // header's text box (`row_height` tall, painted from the header's
    // top edge) and the bottom of the header (`header_height`, 1.2x the
    // line height). No glyph ink — ascender, descender, or a
    // right-aligned title ending flush at the column edge — reaches it,
    // so the pixel at `sep_x` there is "separator blended over header
    // background" for any UI font.
    let header_y = ((layout.row_height + layout.header_height) / 2.0) as i32;
    assert!(
        (header_y as f32) >= layout.row_height && (header_y as f32) < layout.header_height,
        "sanity: header reference y={header_y} should sit below the header text box \
         (row_height {}) and inside the header (header_height {})",
        layout.row_height,
        layout.header_height
    );
    // Row 1, not row 0: `DataTableApp` starts with row 0 selected, and
    // the selection highlight tints the row background under the
    // separator's antialiased blend — comparing against a differently
    // -tinted body row would fail even with the fix correctly applied.
    let row_top = layout.header_height + layout.row_height;
    let body_ys: Vec<i32> =
        ((row_top.ceil() as i32)..((row_top + layout.row_height).floor() as i32)).collect();

    // Antialiasing rasterizes the header's and body's separator rects
    // independently (different heights: `header_height` vs `line_height`),
    // which can land a shared boundary pixel's blend fraction a shade of
    // a channel apart (observed: off by 1/255) even though both are
    // unmistakably "the separator colour blended over the row
    // background" and not "background" or "text ink" — so compare with
    // a small tolerance rather than bit-exact equality.
    fn close(a: (u8, u8, u8), b: (u8, u8, u8), tol: i32) -> bool {
        (a.0 as i32 - b.0 as i32).abs() <= tol
            && (a.1 as i32 - b.1 as i32).abs() <= tol
            && (a.2 as i32 - b.2 as i32).abs() <= tol
    }

    for col_idx in 0..layout.columns.len() - 1 {
        let col = layout.columns[col_idx];
        let sep_x = (col.x + col.width) as i32;
        let header_px = driver.pixel(sep_x, header_y);
        // Body cells have no text padding, so a right-aligned cell's
        // glyphs end flush against the separator and blend into the
        // `sep_x` pixel on whichever scanlines the glyph shapes cover —
        // which scanlines those are depends on the UI font. Scan the
        // whole row and require the separator signature on at least one
        // ink-free scanline: a missing body separator leaves plain row
        // background (or ink) on every scanline and still fails.
        let body_pxs: Vec<(u8, u8, u8)> = body_ys.iter().map(|&y| driver.pixel(sep_x, y)).collect();
        assert!(
            body_pxs.iter().any(|&px| close(px, header_px, 3)),
            "column {col_idx}'s body separator should sit at the same x={sep_x} as the \
             header's: header pixel {header_px:?}, body pixels down the row {body_pxs:?}"
        );
    }
}

// ─── ToolbarButtonSizeDemo: `ButtonSize::Large` on a pixel surface ─────────

/// The ribbon group's `Large` "Bold" child paints its icon and label as
/// two separate runs, the label below the icon, and the group's "Font"
/// caption below the label — icon over label over caption.
#[test]
fn gtk_toolbar_button_size_large_group_child_stacks_above_its_caption() {
    let driver = GtkDriver::new(ToolbarButtonSizeDemo::new(), W, H);
    assert!(
        driver.painted_texts().contains(&"B"),
        "the Large child's icon paints as its own run: {:?}",
        driver.painted_texts()
    );
    let icon = driver.find_bounds("B").expect("icon painted");
    let label = driver.find_bounds("Bold").expect("label painted");
    let caption = driver.find_bounds("Font").expect("caption painted");
    assert!(
        label.y >= icon.y + icon.height - 0.5,
        "{label:?} below {icon:?}"
    );
    assert!(
        caption.y >= label.y + label.height - 0.5,
        "{caption:?} below {label:?}"
    );
    assert!(
        (icon.x + icon.width / 2.0 - (label.x + label.width / 2.0)).abs() < 1.0,
        "icon {icon:?} and label {label:?} share a centre"
    );
}

/// Clicking the stacked "Bold" label fires that child's action.
#[test]
fn gtk_toolbar_button_size_clicking_a_large_group_child_fires_it() {
    let mut driver = GtkDriver::new(ToolbarButtonSizeDemo::new(), W, H);
    let (x, y) = driver.find("Bold").expect("label painted");
    driver.click(x, y);
    driver.render();
    let status = driver.find_bounds("  Bold ").expect("status names Bold");
    assert!(status.y > y, "status line paints below the toolbar");
}

/// The top-level "New" action stacks too, and `l` puts it back on one
/// row.
#[test]
fn gtk_toolbar_button_size_top_level_large_toggles_to_one_row() {
    let mut driver = GtkDriver::new(ToolbarButtonSizeDemo::new(), W, H);
    let icon = driver.find_bounds("+").expect("icon painted");
    let label = driver.find_bounds("New").expect("label painted");
    assert!(label.y > icon.y, "Large: {label:?} below {icon:?}");
    driver.type_char('l');
    driver.render();
    assert!(driver.screen_contains("size:Normal"));
    let label = driver.find_bounds("New").expect("label painted");
    assert!(
        !driver.painted_texts().contains(&"+"),
        "Normal: no separate icon run: {:?}",
        driver.painted_texts()
    );
    assert!(label.y < icon.y + icon.height + label.height);
}

// ─── ToolbarComboDemo: dropdown combos on a pixel surface ──────────────────

fn gtk_toolbar_combo_driver() -> GtkDriver<ToolbarComboDemo> {
    let mut driver = GtkDriver::new(ToolbarComboDemo::new(), W, H);
    driver.set_double_click_folding(false);
    driver
}

/// Click the centre of the first painted run of `text`.
fn gtk_click_text(driver: &mut GtkDriver<ToolbarComboDemo>, text: &str) {
    let b = driver
        .find_bounds(text)
        .unwrap_or_else(|| panic!("{text} painted: {:?}", driver.painted_texts()));
    driver.click(b.x + b.width / 2.0, b.y + b.height / 2.0);
    driver.render();
}

/// A click on the Font combo opens its popup list on a pixel surface;
/// a click on a row commits it under the combo's own id.
#[test]
fn gtk_toolbar_combo_pick_from_popup_commits_under_the_item_id() {
    let mut driver = gtk_toolbar_combo_driver();
    assert!(driver.screen_contains("▾"), "{:?}", driver.painted_texts());
    gtk_click_text(&mut driver, "Calibri");
    assert_eq!(driver.app().last_message, "opened demo:font");
    assert!(
        driver.screen_contains("Verdana"),
        "the list paints every font: {:?}",
        driver.painted_texts()
    );
    gtk_click_text(&mut driver, "Georgia");
    assert_eq!(
        driver.app().last_message,
        "demo:font = Georgia",
        "{:?}",
        driver.painted_texts()
    );
    assert_eq!(driver.app().value("demo:font"), "Georgia");
    assert!(!driver.screen_contains("Verdana"), "the list closed");
}

/// Typing into the editable Size combo on a pixel surface reports each
/// edit and Enter commits the typed value under the combo's id.
#[test]
fn gtk_toolbar_combo_typed_size_commits_under_the_item_id() {
    let mut driver = gtk_toolbar_combo_driver();
    gtk_click_text(&mut driver, "11");
    assert_eq!(driver.app().last_message, "opened demo:size");
    driver.press_named(NamedKey::Backspace);
    driver.press_named(NamedKey::Backspace);
    driver.type_char('1');
    driver.type_char('3');
    assert_eq!(driver.app().last_message, "typing demo:size = 13");
    driver.press_named(NamedKey::Enter);
    assert_eq!(driver.app().last_message, "demo:size = 13");
    assert_eq!(driver.app().value("demo:size"), "13");
}

// ─── ToolbarStackDemo: stacked small-button columns on a pixel surface ─────

/// The absolute bounds of the toolbar group child whose action id is
/// `id`, resolved by the driver's own backend at the rect the demo
/// paints (and hit-tests) its toolbar in.
fn gtk_toolbar_stack_child(driver: &GtkDriver<ToolbarStackDemo>, id: &str) -> quadraui::Rect {
    use quadraui::DrawsPrimitives;
    let backend = driver.backend();
    let rect = ToolbarStackDemo::toolbar_rect(backend);
    let layout = backend.layout_primitive(rect, &driver.app().toolbar());
    let child = layout
        .layout
        .visible_items
        .iter()
        .flat_map(|vis| vis.group_children.iter())
        .find(|c| c.action_id.as_ref().map(|a| a.as_str()) == Some(id))
        .unwrap_or_else(|| panic!("{id} has a group-child entry"));
    quadraui::Rect::new(
        rect.x + child.bounds.x,
        rect.y + child.bounds.y,
        child.bounds.width,
        child.bounds.height,
    )
}

/// Cut / Copy / Painter stack in one column beside the `Large` Paste on
/// a pixel surface too: three rows tiling exactly the Paste button's
/// height, each label painted inside its own row, top to bottom.
#[test]
fn gtk_toolbar_stack_three_small_buttons_match_the_large_paste_height() {
    let driver = GtkDriver::new(ToolbarStackDemo::new(), W, H);
    let paste = gtk_toolbar_stack_child(&driver, "demo:paste");
    let rows =
        ["demo:cut", "demo:copy", "demo:painter"].map(|id| gtk_toolbar_stack_child(&driver, id));
    assert!(rows[0].x > paste.x, "the stack sits right of Paste");
    for r in &rows[1..] {
        assert!((r.x - rows[0].x).abs() < 0.5, "one column: {rows:?}");
    }
    assert!(
        (rows[0].y - paste.y).abs() < 0.5,
        "starts on Paste's top edge"
    );
    for pair in rows.windows(2) {
        assert!(
            (pair[1].y - (pair[0].y + pair[0].height)).abs() < 0.5,
            "rows tile with no gap: {rows:?}"
        );
    }
    let total: f32 = rows.iter().map(|r| r.height).sum();
    assert!(
        (total - paste.height).abs() < 0.5,
        "three rows ({total}) span the Large Paste's height ({})",
        paste.height
    );
    for (label, row) in ["Cut", "Copy", "Painter"].iter().zip(&rows) {
        let text = driver
            .find_bounds(label)
            .unwrap_or_else(|| panic!("{label} painted: {:?}", driver.painted_texts()));
        let mid = text.y + text.height / 2.0;
        assert!(
            mid >= row.y && mid <= row.y + row.height,
            "{label}'s text {text:?} paints inside its own row {row:?}"
        );
    }
}

/// Each stacked button — and the Large Paste beside them — fires its own
/// id when clicked at the centre of its own row.
#[test]
fn gtk_toolbar_stack_each_inner_button_fires_by_its_own_id() {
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
        let mut driver = GtkDriver::new(ToolbarStackDemo::new(), W, H);
        let b = gtk_toolbar_stack_child(&driver, id);
        driver.click(b.x + b.width / 2.0, b.y + b.height / 2.0);
        driver.render();
        let fired = format!("  fired {id} ");
        assert!(
            driver.screen_contains(&fired),
            "a click inside {id}'s row fires it: {:?}",
            driver.painted_texts()
        );
    }
}

// ─── ToolbarApp / ShellApp / MenuBarApp: using paint-time text recording ──
//
// These three apps are driven by assertions on text painted by the rasteriser
// and recorded into `GtkBackend::painted_text` (toolbar buttons, tree rows,
// menu-bar items). These are behavioral round trips with the TUI suite.

/// GTK twin of `tui_example_driver.rs`'s
/// `toolbar_initial_screen_paints_action_buttons`.
#[test]
fn toolbar_initial_screen_paints_action_buttons() {
    let driver = GtkDriver::new(ToolbarApp::new(), W, H);
    let painted = driver.painted_texts();
    for label in ["Continue", "Pause", "Filter", "Reset"] {
        assert!(
            driver.screen_contains(label),
            "{label} button should be painted: {painted:?}"
        );
    }
    // "Debug" is permanently disabled but must still be painted (dimmed).
    assert!(
        driver.screen_contains("Debug"),
        "disabled Debug button should still be painted: {painted:?}"
    );
}

/// GTK twin of `tui_example_driver.rs`'s
/// `toolbar_click_fires_action_without_focus`: a click round-trips paint
/// → hit_test → handle → state → re-render with **no hardcoded
/// coordinates**, on a primitive whose labels only became locatable in
#[test]
fn toolbar_clicking_filter_toggles_it_without_keyboard_focus() {
    let mut driver = GtkDriver::new(ToolbarApp::new(), W, H);
    // Two deliberate single clicks at the same spot, back to back, with
    // no real GDK press-count or wall-clock gap between them — without
    // this, `crate::dispatch::DoubleClickDetector` could
    // fold the second press into a `DoubleClick` instead of a second
    // `MouseDown`, and `ToolbarApp` doesn't bind `DoubleClick` at all.
    // Mirrors `tui_example_driver.rs`'s identical
    // `set_double_click_folding(false)` calls for the same reason.
    driver.set_double_click_folding(false);
    assert!(
        !driver.screen_contains("Filter on"),
        "filter should start off: {:?}",
        driver.painted_texts()
    );

    let (x, y) = driver
        .find("Filter")
        .expect("Filter toolbar button should be painted with locatable bounds");
    // `ToolbarApp` follows the press-then-release click contract (fire
    // only if the release lands on the same button as the press), so this
    // also proves the recorded label rect sits inside the button's hit
    // region for *both* events, not just one.
    driver.mouse_down(x, y);
    let reaction = driver.mouse_up(x, y);

    assert_eq!(reaction, Reaction::Redraw, "click should trigger a redraw");
    assert!(
        driver.screen_contains("Filter on"),
        "clicking Filter should flip it on and update the status: {:?}",
        driver.painted_texts()
    );

    // Same coordinates, second click — toggles back off.
    driver.mouse_down(x, y);
    driver.mouse_up(x, y);
    assert!(
        driver.screen_contains("Filter off"),
        "a second click should toggle the filter back off: {:?}",
        driver.painted_texts()
    );
}

/// `ShellApp`'s sidebar rows are painted by `TreeView`'s paint. Clicking one by
/// text (not by coordinate) must select it, which the main-content label
/// echoes — the shell round trip the GTK suite could not assert before
#[test]
fn shell_app_clicking_a_sidebar_tree_row_selects_it() {
    let mut driver = GtkDriver::new(ShellApp::new(), SHELL_W, SHELL_H);
    assert!(
        driver.screen_contains("Selected: nothing selected"),
        "nothing should be selected on the initial frame: {:?}",
        driver.painted_texts()
    );

    let (x, y) = driver
        .find("backend.rs")
        .expect("sidebar tree row should be painted with locatable bounds");
    let reaction = driver.click(x, y);

    assert_eq!(
        reaction,
        Reaction::Redraw,
        "clicking a sidebar row should redraw"
    );
    assert!(
        !driver.screen_contains("Selected: nothing selected"),
        "the click should have selected a row: {:?}",
        driver.painted_texts()
    );
    assert!(
        driver.screen_contains("Selected: section"),
        "the main-content label should name the selected section/row: {:?}",
        driver.painted_texts()
    );
}

/// `MenuBarApp`'s items are painted by the menu bar widget. Clicking one by
/// text opens its dropdown — and the dropdown's own items become
/// locatable in the same map, so the whole menu interaction is now
/// scriptable coordinate-free on GTK.
#[test]
fn menu_bar_clicking_an_item_opens_its_dropdown() {
    let mut driver = GtkDriver::new(MenuBarApp::new(), W, H);
    assert!(
        driver.screen_contains("menu closed"),
        "no menu should be open initially: {:?}",
        driver.painted_texts()
    );

    let (x, y) = driver
        .find("View")
        .expect("menu bar item should be painted with locatable bounds");
    let reaction = driver.click(x, y);

    assert_eq!(reaction, Reaction::Redraw, "opening a menu should redraw");
    assert!(
        driver.screen_contains("menu open"),
        "clicking the View item should open its dropdown: {:?}",
        driver.painted_texts()
    );
}

/// Dragging the divider immediately before the last column (Age | Restarts)
/// must widen Age when dragged right.
#[test]
fn data_table_divider_before_last_column_widens_on_right_drag() {
    let mut driver = GtkDriver::new(DataTableApp::new(), DT_W, DT_H);

    let before = driver.app().resolved_column_widths(driver.backend())[2];

    let layout = driver.app().table_layout(driver.backend());
    let age = layout.columns[2];
    let divider_x = age.x + age.width;
    let divider_y = layout.header_height / 2.0;
    driver.drag(divider_x, divider_y, divider_x + 80.0, divider_y);

    let widened = driver.app().resolved_column_widths(driver.backend())[2];
    assert!(
        widened > before,
        "dragging the divider before the last column right should widen it: \
         before={before}, after={widened}"
    );
}

// ─── WorkspaceDemo: a `Workspace` strip inside a ShellView panel ───────────
//
// GTK twin of `tests/tui_example_driver.rs`'s workspace set. Same
// `ShellApp`, so the workspace is driven through the Pango-measured
// tab-bar rasteriser — which, unlike the TUI one, reports its own
// `corrected_scroll_offset` and therefore exercises `Workspace`'s
// second, corrected layout pass. Kept deliberately thin per this file's
// scope note; the exhaustive behaviour matrix lives on the TUI side and in
// `compose::workspace`'s own unit tests.

fn workspace_bar_id() -> quadraui::WidgetId {
    quadraui::WidgetId::new(workspace_demo::BAR_ID)
}

#[test]
fn workspace_paints_a_tab_per_document_and_the_active_body() {
    let driver = driver_with_shell(WorkspaceDemo::new(), WorkspaceDemo::config(), W, H);
    for (_, label) in workspace_demo::INITIAL {
        assert!(
            driver.screen_contains(label),
            "every open document gets a tab ({label} missing)"
        );
    }
    assert!(
        driver.screen_contains("viewing: doc:alpha"),
        "the host paints the active document's body itself"
    );
}

#[test]
fn workspace_clicking_a_tab_activates_that_document() {
    // No hardcoded pixels: the click target comes from the `TabBarLayout`
    // the GTK rasteriser cached for this bar on the last paint.
    let mut driver = driver_with_shell(WorkspaceDemo::new(), WorkspaceDemo::config(), W, H);
    let (x, y) = driver
        .tab_center(&workspace_bar_id(), 1)
        .expect("tab 1 should have painted geometry");
    let reaction = driver.click(x, y);

    assert_eq!(reaction, Reaction::Redraw, "click should trigger a redraw");
    assert!(
        driver.screen_contains("viewing: doc:beta"),
        "clicking tab 1's body activates it"
    );
}

#[test]
fn workspace_clicking_close_glyph_closes_and_activates_the_right_neighbour() {
    let mut driver = driver_with_shell(WorkspaceDemo::new(), WorkspaceDemo::config(), W, H);
    let (x, y) = driver
        .tab_close_center(&workspace_bar_id(), 0)
        .expect("tab 0 should paint a close glyph");
    driver.click(x, y);

    assert!(
        driver.screen_contains("closed doc:alpha"),
        "clicking the × must close, not merely activate"
    );
    assert!(
        driver.screen_contains("viewing: doc:beta"),
        "closing the active document activates its right-hand neighbour"
    );
}

#[test]
fn workspace_ctrl_tab_cycles_and_wraps() {
    let mut driver = driver_with_shell(WorkspaceDemo::new(), WorkspaceDemo::config(), W, H);
    for expected in ["doc:beta", "doc:gamma", "doc:alpha"] {
        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Tab),
            modifiers: Modifiers {
                ctrl: true,
                ..Modifiers::default()
            },
            repeat: false,
        });
        assert!(
            driver.screen_contains(&format!("viewing: {expected}")),
            "Ctrl+Tab should step (and wrap) to {expected}"
        );
    }
}

// ─── SplitApp: the shared `PaintSurface` divider paint ──────────────────────
//
// Driver-tier cover for `primitives::split::native_surface_paint::paint`,
// the shared implementation for divider fills. The GTK backend drives the
// *same* backend-agnostic `SplitApp` the `gtk_split` example runs through
// `draw_primitive` -> the shared paint, and asserts on real Cairo
// pixels rather than on a recorded call list.
//
// `Split` paints no text at all (see `GtkDriver::painted_texts`' doc), so
// `find`/`screen_contains` can't locate the divider. Scanning for the
// divider's own painted colour is the equivalent move — still derived from
// the surface, never a hardcoded coordinate.

/// Longest contiguous run of `theme.separator`-coloured pixels along row
/// `y`, as `(start_x, len)`. `None` if the row has none.
fn separator_run_in_row(driver: &mut GtkDriver<SplitApp>, y: i32) -> Option<(i32, i32)> {
    let sep = Theme::default().separator;
    let mut best: Option<(i32, i32)> = None;
    let mut run_start: Option<i32> = None;
    for x in 0..=W {
        let hit = x < W && driver.pixel(x, y) == (sep.r, sep.g, sep.b);
        match (hit, run_start) {
            (true, None) => run_start = Some(x),
            (false, Some(s)) => {
                let len = x - s;
                if best.is_none_or(|(_, bl)| len > bl) {
                    best = Some((s, len));
                }
                run_start = None;
            }
            _ => {}
        }
    }
    best
}

/// Column twin of [`separator_run_in_row`] — `(start_y, len)` down `x`.
fn separator_run_in_col(driver: &mut GtkDriver<SplitApp>, x: i32) -> Option<(i32, i32)> {
    let sep = Theme::default().separator;
    let mut best: Option<(i32, i32)> = None;
    let mut run_start: Option<i32> = None;
    // Stop above the status bar, which is chrome this primitive doesn't own.
    let limit = H - 40;
    for y in 0..=limit {
        let hit = y < limit && driver.pixel(x, y) == (sep.r, sep.g, sep.b);
        match (hit, run_start) {
            (true, None) => run_start = Some(y),
            (false, Some(s)) => {
                let len = y - s;
                if best.is_none_or(|(_, bl)| len > bl) {
                    best = Some((s, len));
                }
                run_start = None;
            }
            _ => {}
        }
    }
    best
}

/// The shared paint fills a thin sash — one visual pixel wide — centred
/// inside `SplitLayout::divider_bounds`'s wider (`GTK_DIVIDER_PX = 4`) hit
/// band, in `theme.separator` and nothing else: a vertical line, roughly
/// centred for the app's default 0.5 ratio, with both panes left untouched.
#[test]
fn split_divider_paints_a_separator_band_through_the_shared_paint_surface_path() {
    let mut driver = GtkDriver::new(SplitApp::new(), W, H);
    // Well below the pane labels' one-line-high status bars, well above
    // the bottom status bar.
    let row = H / 2;

    let (x, len) = separator_run_in_row(&mut driver, row)
        .expect("the split should paint a separator-coloured divider sash");

    assert!(
        (1..=2).contains(&len),
        "divider sash should paint as a thin ~1px line, got {len}px",
    );
    // Default ratio is 0.5, so the band sits near the middle — asserted as
    // a broad window, not an exact pixel, so font metrics can't break it.
    let centre = x as f32 + len as f32 / 2.0;
    assert!(
        (centre - W as f32 / 2.0).abs() < 20.0,
        "0.5 ratio should centre the divider, got centre={centre}",
    );

    // Panes are unpainted by the primitive: a column well inside the first
    // pane has no separator pixels at all.
    assert_eq!(
        separator_run_in_col(&mut driver, 20),
        None,
        "split paints chrome only — the first pane must be left to the host",
    );
}

/// Toggling direction re-runs the same shared paint against the other
/// `SplitDirection`'s `divider_bounds`: the band stops being a column and
/// becomes a row. Catches a paint that ignored the resolved layout.
#[test]
fn split_toggling_direction_repaints_the_divider_as_a_horizontal_band() {
    let mut driver = GtkDriver::new(SplitApp::new(), W, H);
    assert_eq!(
        separator_run_in_col(&mut driver, 20),
        None,
        "horizontal split has no divider pixels in the first pane's column",
    );

    driver.type_char('v');

    let (y, len) = separator_run_in_col(&mut driver, 20)
        .expect("a Vertical split's divider spans the full width, so column x=20 crosses it");
    assert!(
        (1..=2).contains(&len),
        "divider sash should paint as a thin ~1px line, got {len}px",
    );
    assert!(
        y > 0 && y < H - 40,
        "the divider band should sit inside the split area, got y={y}",
    );
}

/// Paint↔hit-test round trip across the shared path: a drag that starts on
/// the *painted* divider must be recognised as `SplitHit::Divider` by the
/// layout that painted it, and the next frame must repaint the band at the
/// new ratio. A paint that drifted from `layout_primitive`'s geometry
/// would fail here even though both halves looked right in isolation.
#[test]
fn split_dragging_the_painted_divider_moves_it_and_updates_the_ratio() {
    let mut driver = GtkDriver::new(SplitApp::new(), W, H);
    assert!(
        driver.screen_contains("ratio: 50% (H)"),
        "starts centred 50/50",
    );

    let row = H / 2;
    let (before_x, before_len) =
        separator_run_in_row(&mut driver, row).expect("divider should be painted");
    let grab_x = before_x as f32 + before_len as f32 / 2.0;

    let target_x = grab_x - 150.0;
    driver.drag(grab_x, row as f32, target_x, row as f32);

    let (after_x, after_len) = separator_run_in_row(&mut driver, row)
        .expect("divider should still be painted after the drag");
    let after_centre = after_x as f32 + after_len as f32 / 2.0;

    assert!(
        after_centre < grab_x - 100.0,
        "dragging 150px left should move the painted divider left by roughly that much: \
         before={grab_x}, after={after_centre}",
    );
    assert!(
        !driver.screen_contains("ratio: 50% (H)"),
        "the status bar ratio should follow the divider away from 50%",
    );
}

// ─── solid fill vs status bar mechanism ─────────────────────────────────────
//
// A caller that hands a status bar a row rect taller than
// the backend's `current_line_height` receives a fill exactly as tall as the
// rect. A solid `Canvas` fill also fills the whole rect with no segment/text
// layout — a cheaper primitive.

/// Paints one rect, taller than the backend's default line height, with each
/// of the two candidate primitives — a `StatusBar` through the widget
/// contract and a solid `Canvas` fill — side by side so a single frame can assert on both.
struct SolidFillVsStatusBarProbe;

/// Height of the probe rects — comfortably taller than any backend's
/// default `current_line_height` so a fill that silently caps at
/// `current_line_height` is unambiguously distinguishable from one that
/// covers the whole rect.
const PROBE_RECT_HEIGHT: f32 = 120.0;
const PROBE_FILL_COLOR: quadraui::Color = quadraui::Color::rgb(100, 100, 110);

impl quadraui::AppLogic for SolidFillVsStatusBarProbe {
    type AreaId = ();

    fn render(&self, backend: &mut dyn quadraui::Backend, _area: ()) {
        use quadraui::{DrawsPrimitives, StatusBar, StatusBarSegment, WidgetId};

        let status_bar_rect = quadraui::Rect::new(0.0, 0.0, 40.0, PROBE_RECT_HEIGHT);
        let bar = StatusBar {
            id: WidgetId::new("probe:status-bar-fill"),
            left_segments: vec![StatusBarSegment {
                text: "    ".to_string(),
                fg: PROBE_FILL_COLOR,
                bg: PROBE_FILL_COLOR,
                bold: false,
                action_id: None,
            }],
            right_segments: vec![],
        };
        let _ = backend.draw_dyn(status_bar_rect, &bar, &());

        let solid_fill_rect = quadraui::Rect::new(60.0, 0.0, 40.0, PROBE_RECT_HEIGHT);
        backend.draw_dyn(
            solid_fill_rect,
            &quadraui::testing::solid_canvas(solid_fill_rect, PROBE_FILL_COLOR),
            &(),
        );
    }

    fn handle(&mut self, _event: UiEvent, _backend: &mut dyn quadraui::Backend) -> Reaction {
        Reaction::Continue
    }
}

/// A status bar painted through the widget contract must fill the *whole*
/// rect it's given — no `current_line_height` ceiling. Sampling near the bottom of a
/// `PROBE_RECT_HEIGHT`-tall rect must land on the fill.
#[test]
fn status_bar_fills_a_rect_taller_than_line_height_completely() {
    let mut driver = GtkDriver::new(SolidFillVsStatusBarProbe, 200, PROBE_RECT_HEIGHT as i32);
    let near_bottom_y = (PROBE_RECT_HEIGHT - 4.0) as i32;

    assert_eq!(
        driver.pixel(20, near_bottom_y),
        (PROBE_FILL_COLOR.r, PROBE_FILL_COLOR.g, PROBE_FILL_COLOR.b),
        "a status bar must fill all the way to the bottom of a \
         rect taller than current_line_height (#1179) — a caller-supplied rect \
         taller than the chrome line height must not leave an unpainted strip",
    );
}

/// A solid `Canvas` fill must
/// fill the *whole* rect it's given — no `current_line_height` ceiling, no
/// per-row seams. Sampling top, middle, and near the bottom of the same
/// `PROBE_RECT_HEIGHT`-tall rect must all land on the fill color.
#[test]
fn draw_solid_fill_fills_a_rect_taller_than_line_height_completely() {
    let mut driver = GtkDriver::new(SolidFillVsStatusBarProbe, 200, PROBE_RECT_HEIGHT as i32);
    let expected = (PROBE_FILL_COLOR.r, PROBE_FILL_COLOR.g, PROBE_FILL_COLOR.b);

    for y in [
        2,
        (PROBE_RECT_HEIGHT / 2.0) as i32,
        (PROBE_RECT_HEIGHT - 4.0) as i32,
    ] {
        assert_eq!(
            driver.pixel(80, y),
            expected,
            "the solid fill should cover the entire rect height, including y={y}",
        );
    }
}

// ─── SidebarPanelBody ───────────────────────────────────────────────────

const SIDEBAR_PANEL_BODY_W: i32 = 300;
const SIDEBAR_PANEL_BODY_H: i32 = 240;

/// Smoke test for the `gtk_sidebar_panel_body` example. The default mode is
/// `HeaderAndSearch`, so both the header label and the search placeholder
/// should be visible.
#[test]
fn sidebar_panel_body_gtk_initial_paint_shows_header_and_search() {
    let driver = GtkDriver::new(
        SidebarPanelBodyDemo::new(),
        SIDEBAR_PANEL_BODY_W,
        SIDEBAR_PANEL_BODY_H,
    );
    assert!(
        driver.screen_contains("ITEMS"),
        "header label should be painted"
    );
    assert!(
        driver.screen_contains("Filter items"),
        "search placeholder should be painted in HeaderAndSearch mode"
    );
    assert!(
        driver.screen_contains("item0"),
        "tree body should paint its rows"
    );
}

/// Cycling to `Header`-only chrome (no search row) must still paint the header
/// label — and must no longer show the search placeholder text, which only
/// ever appears in `HeaderAndSearch` mode.
#[test]
fn sidebar_panel_body_gtk_header_only_mode_paints_header_without_search_placeholder() {
    // Wide enough that the status bar's `chrome=header last: …` segment
    // paints unclipped next to the key hint, so its text is findable.
    let mut driver = GtkDriver::new(
        SidebarPanelBodyDemo::new(),
        SIDEBAR_PANEL_BODY_W * 2,
        SIDEBAR_PANEL_BODY_H,
    );
    driver.type_char('c'); // HeaderAndSearch → None
    driver.type_char('c'); // None → Header

    assert!(
        driver.screen_contains("chrome=header"),
        "status bar should confirm Header-only mode"
    );
    assert!(
        driver.screen_contains("ITEMS"),
        "header row should still be visible"
    );
    assert!(
        !driver.screen_contains("Filter items"),
        "search row/placeholder must not appear in header-only mode"
    );
    assert!(
        driver.screen_contains("item0"),
        "tree body should still paint its rows beneath the header-only chrome"
    );
}

// ─── ContextMenuStyleDemo: MenuStyle + ContextMenuController ───────────────

/// Wide enough that the demo's status line fits unsqueezed under a wide
/// sans font: with DejaVu Sans the "Last action" and "style=… effective=…"
/// segments plus padding, edge insets and the group gap need about 419px,
/// and a narrower bar ellipsizes the left segment the assertions read.
const CTX_MENU_W: i32 = 480;
const CTX_MENU_H: i32 = 300;

/// Opening a context menu through `ContextMenuController::open` with the
/// resolved `Custom` style paints it and makes it hit-testable — clicking an
/// item delivers `UiEvent::ContextMenuItemActivated` with the right id. GTK
/// has no native_menu capability, so `Auto` (the default) already resolves
/// `Custom` here.
#[test]
fn context_menu_style_demo_gtk_click_activates_item() {
    let mut driver = GtkDriver::new(ContextMenuStyleDemo::new(), CTX_MENU_W, CTX_MENU_H);
    assert!(
        driver.screen_contains("effective=custom"),
        "GTK has no native_menu capability, so Auto must resolve Custom"
    );

    driver.dispatch(UiEvent::MouseDown {
        widget: None,
        button: MouseButton::Right,
        position: Point::new(50.0, 50.0),
        modifiers: Modifiers::default(),
    });
    assert!(
        driver.screen_contains("Copy"),
        "right-click should paint the context menu"
    );

    let (x, y) = driver
        .find("Copy")
        .unwrap_or_else(|| panic!("'Copy' must be visible after right-click"));
    driver.click(x, y);

    assert!(
        driver.screen_contains("Last action: ctx.copy"),
        "clicking Copy should deliver ContextMenuItemActivated(ctx.copy)"
    );
    assert!(
        !driver.screen_contains("Cut"),
        "the menu should close after activation"
    );
}

/// Escape dismisses the painted menu and delivers
/// `UiEvent::ContextMenuDismissed` without activating anything.
#[test]
fn context_menu_style_demo_gtk_escape_dismisses() {
    let mut driver = GtkDriver::new(ContextMenuStyleDemo::new(), CTX_MENU_W, CTX_MENU_H);
    driver.dispatch(UiEvent::MouseDown {
        widget: None,
        button: MouseButton::Right,
        position: Point::new(50.0, 50.0),
        modifiers: Modifiers::default(),
    });
    assert!(driver.screen_contains("Copy"));

    driver.press_named(NamedKey::Escape);
    assert!(
        !driver.screen_contains("Copy"),
        "Escape should dismiss the painted menu"
    );
    assert!(
        !driver.screen_contains("Last action"),
        "dismissal must not report an activated action"
    );
}

// ─── SubmenuApp: pull-right cascading submenus ──────────────────────────────
//
// Same `SubmenuApp` as `tui_submenu`/`gtk_submenu` — driven entirely through
// the `ContextMenu` widget / `AppMenu`, proving that GTK's shared
// `native_surface_paint::paint` renders the `▶` affordance and that the
// cascading open/close/click state machine behaves the same as it does on TUI.

const SUBMENU_W: i32 = 500;
const SUBMENU_H: i32 = 400;

#[test]
fn submenu_context_menu_click_opens_nested_level_and_activates_leaf() {
    let mut driver = GtkDriver::new(SubmenuApp::new(), SUBMENU_W, SUBMENU_H);

    driver.dispatch(UiEvent::MouseDown {
        widget: None,
        button: MouseButton::Right,
        position: Point::new(60.0, 60.0),
        modifiers: Modifiers::default(),
    });
    assert!(
        driver.screen_contains("Refactor"),
        "right-click should paint the root context menu: {:?}",
        driver.painted_texts()
    );

    let (x, y) = driver
        .find("Refactor")
        .expect("Refactor (a submenu parent) should be locatable");
    driver.click(x, y);
    assert!(
        driver.screen_contains("Rename") && driver.screen_contains("Extract"),
        "clicking a submenu-parent item should open its pull-right child: {:?}",
        driver.painted_texts()
    );

    let (rx, ry) = driver
        .find("Rename")
        .expect("Rename should be locatable once the submenu is open");
    driver.click(rx, ry);

    assert!(
        driver.screen_contains("activated: rename"),
        "clicking a leaf in the nested submenu should activate it: {:?}",
        driver.painted_texts()
    );
    assert!(
        !driver.screen_contains("Cut"),
        "activating an item should close the whole menu stack: {:?}",
        driver.painted_texts()
    );
}

#[test]
fn submenu_menu_bar_dropdown_opens_two_nested_levels() {
    let mut driver = GtkDriver::new(SubmenuApp::new(), SUBMENU_W, SUBMENU_H);

    let (x, y) = driver
        .find("View")
        .expect("menu bar item should be painted with locatable bounds");
    driver.click(x, y);
    assert!(
        driver.screen_contains("Export"),
        "View dropdown should be open: {:?}",
        driver.painted_texts()
    );

    let (ex, ey) = driver
        .find("Export")
        .expect("Export (depth-1 submenu parent) should be locatable");
    driver.click(ex, ey);
    assert!(
        driver.screen_contains("PNG") && driver.screen_contains("SVG"),
        "clicking Export should open its pull-right child: {:?}",
        driver.painted_texts()
    );

    let (px, py) = driver
        .find("PNG")
        .expect("PNG (depth-2 submenu parent) should be locatable");
    driver.click(px, py);
    assert!(
        driver.screen_contains("Lossless") && driver.screen_contains("Compressed"),
        "clicking PNG should open a third nested level: {:?}",
        driver.painted_texts()
    );

    let (lx, ly) = driver
        .find("Lossless")
        .expect("Lossless should be locatable at the third nested level");
    driver.click(lx, ly);
    assert!(
        driver.screen_contains("activated: export-png-lossless"),
        "activating the deepest leaf should report its id: {:?}",
        driver.painted_texts()
    );
}

// ─── FormScrollApp: keyboard editing of Form text fields (GTK) ────────────
//
// GUI-reference leg of `tests/tui_example_driver.rs`'s "FormScrollApp"
// block: same `AppLogic`, same `ScrolledForm::handle_event` doing all
// the key decoding, this time painted by the GTK rasteriser via
// `primitives/form.rs::paint_bracketed_text`. Proves the keyboard-editing
// wiring in `primitives::form::contract` is backend-agnostic rather than an
// artifact of how TUI happens to render a `TextInput`.

const FORM_SCROLL_W: i32 = 900;
const FORM_SCROLL_H: i32 = 700;

#[test]
fn form_scroll_gtk_typing_into_the_focused_name_field_edits_it() {
    let mut driver = GtkDriver::new(FormScrollApp::new(), FORM_SCROLL_W, FORM_SCROLL_H);

    // `FormScrollApp::new()` starts with the name field already focused.
    driver.type_char('J');
    driver.type_char('o');
    driver.type_char('e');

    // The Name field's value paints as its own standalone run, exactly
    // `"Joe"` (`paint_bracketed_text`'s unselected-text branch) — unlike
    // the status bar's run, which is the whole segment string
    // (`" scroll=0 | name = \"Joe\" "`). Asserting an *exact* match
    // (rather than `contains`) ties this to the form field itself having
    // painted the typed value, not just the status bar's echo of the
    // emitted event, and sidesteps `GtkBackend::painted_text`'s double
    // bookkeeping for hand-rolled labels like the status bar (recorded
    // once logically by `draw_status_bar`, once again as a Pango glyph
    // run — see that field's doc) that would otherwise throw off a
    // substring-count assertion.
    let texts = driver.painted_texts();
    assert_eq!(
        texts.iter().filter(|t| **t == "Joe").count(),
        1,
        "expected exactly one painted run containing exactly \"Joe\" — the \
         rendered Name field's value: {texts:?}"
    );
    assert!(
        driver.screen_contains("name = \"Joe\""),
        "each keystroke should emit FormEvent::TextInputChanged, logged to \
         the status bar: {:?}",
        driver.painted_texts()
    );
}

#[test]
fn form_scroll_gtk_tab_moves_focus_from_name_to_first_toggle_and_back() {
    let mut driver = GtkDriver::new(FormScrollApp::new(), FORM_SCROLL_W, FORM_SCROLL_H);

    driver.press_named(NamedKey::Tab);
    assert!(
        driver.screen_contains("focus → toggle-0"),
        "Tab from the name field should move focus to the first toggle: {:?}",
        driver.painted_texts()
    );

    driver.press_named(NamedKey::BackTab);
    assert!(
        driver.screen_contains("focus → name"),
        "Shift+Tab (BackTab) should move focus back to the name field: {:?}",
        driver.painted_texts()
    );

    // Typing now edits the name field again, confirming focus actually
    // round-tripped rather than merely logging the right id.
    driver.type_char('X');
    assert!(
        driver.screen_contains("name = \"X\""),
        "after Tab then Shift+Tab, typing should still reach the name field: {:?}",
        driver.painted_texts()
    );
}

/// Window sizes the `ScrollView` demo scenarios each run at. The same
/// assertions have to hold at every one of them: the demo's geometry is
/// a function of the backend's viewport, so a host that hands the
/// backend a different window must not change the scroll behaviour.
const SCROLL_VIEW_WINDOWS: [(i32, i32); 2] = [(400, 300), (280, 170)];

/// Row indices the demo currently paints, ascending, parsed back out of
/// the painted text runs. Assertions are phrased in terms of *which rows
/// are on screen*, so they hold for any viewport the host hands the
/// backend instead of only the size this file asks for.
fn painted_rows(driver: &GtkDriver<ScrollViewDemo>) -> Vec<usize> {
    let mut rows: Vec<usize> = driver
        .painted_texts()
        .iter()
        .filter_map(|text| text.trim().strip_prefix("row ")?.parse::<usize>().ok())
        .collect();
    rows.sort_unstable();
    rows
}

fn first_painted_row(driver: &GtkDriver<ScrollViewDemo>) -> usize {
    *painted_rows(driver)
        .first()
        .expect("the demo always paints at least one row")
}

fn last_painted_row(driver: &GtkDriver<ScrollViewDemo>) -> usize {
    *painted_rows(driver)
        .last()
        .expect("the demo always paints at least one row")
}

/// Centre of the demo's scrollbar track, derived from the backend's own
/// viewport rather than from the requested window size.
fn scroll_view_track_x(driver: &GtkDriver<ScrollViewDemo>) -> f32 {
    let viewport = quadraui::Backend::viewport(driver.backend());
    viewport.width - scroll_view_demo::SCROLLBAR_WIDTH / 2.0
}

/// Vertical span of the scrollbar track, taken from the same viewport.
fn scroll_view_track_span(driver: &GtkDriver<ScrollViewDemo>) -> (f32, f32) {
    let viewport = quadraui::Backend::viewport(driver.backend());
    (0.0, viewport.height)
}

fn scroll_view_wheel(driver: &mut GtkDriver<ScrollViewDemo>, notches: f32) -> Reaction {
    let viewport = quadraui::Backend::viewport(driver.backend());
    let position = Point::new(viewport.width / 2.0, viewport.height / 2.0);
    driver.dispatch(UiEvent::Scroll {
        widget: None,
        delta: quadraui::ScrollDelta::new(0.0, notches),
        position,
    })
}

#[test]
fn scroll_view_gtk_wheel_scrolls_the_row_list() {
    for (width, height) in SCROLL_VIEW_WINDOWS {
        scroll_view_wheel_scenario(width, height);
    }
}

fn scroll_view_wheel_scenario(width: i32, height: i32) {
    let mut driver = GtkDriver::new(ScrollViewDemo::new(), width, height);
    assert_eq!(
        first_painted_row(&driver),
        0,
        "row 0 should be painted at the top before any scrolling (window {width}x{height}): {:?}",
        driver.painted_texts()
    );
    let bottom_row = scroll_view_demo::ROW_COUNT - 1;
    let initial_last = last_painted_row(&driver);
    assert!(
        initial_last < bottom_row,
        "the row list must overflow its viewport for this test to mean anything (window {width}x{height}): {:?}",
        driver.painted_texts()
    );

    // `ScrollView::handle_wheel` treats `delta.y` as a notch count,
    // multiplied by the caller's step, so one notch scrolls the band of
    // painted rows down without jumping to either extreme.
    let reaction = scroll_view_wheel(&mut driver, 1.0);
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "a wheel scroll should redraw (window {width}x{height})"
    );
    assert!(
        first_painted_row(&driver) > 0,
        "one notch should scroll the top row out of view (window {width}x{height}): {:?}",
        driver.painted_texts()
    );
    assert!(
        last_painted_row(&driver) > initial_last,
        "one notch should bring deeper rows into view (window {width}x{height}): {:?}",
        driver.painted_texts()
    );

    // Enough notches to reach the end: the clipped band stops at the last
    // row instead of scrolling past it, and further notches are absorbed.
    for _ in 0..scroll_view_demo::ROW_COUNT {
        scroll_view_wheel(&mut driver, 1.0);
    }
    assert_eq!(
        last_painted_row(&driver),
        bottom_row,
        "scrolling to the end should paint the final row (window {width}x{height}): {:?}",
        driver.painted_texts()
    );
    assert!(
        first_painted_row(&driver) > 0,
        "at the end of the list the first rows should be clipped away (window {width}x{height}): {:?}",
        driver.painted_texts()
    );
    assert_eq!(
        scroll_view_wheel(&mut driver, 1.0),
        Reaction::Continue,
        "a notch past the end of the content should not redraw (window {width}x{height})"
    );

    // And back up again — the offset is clamped, not accumulated past zero.
    for _ in 0..scroll_view_demo::ROW_COUNT {
        scroll_view_wheel(&mut driver, -1.0);
    }
    assert_eq!(
        first_painted_row(&driver),
        0,
        "scrolling back up should return row 0 to the top (window {width}x{height}): {:?}",
        driver.painted_texts()
    );
}

#[test]
fn scroll_view_gtk_dragging_the_scrollbar_thumb_scrolls_the_row_list() {
    for (width, height) in SCROLL_VIEW_WINDOWS {
        scroll_view_drag_scenario(width, height);
    }
}

fn scroll_view_drag_scenario(width: i32, height: i32) {
    let mut driver = GtkDriver::new(ScrollViewDemo::new(), width, height);
    assert_eq!(
        first_painted_row(&driver),
        0,
        "row 0 should be painted at the top before any dragging (window {width}x{height}): {:?}",
        driver.painted_texts()
    );

    // The scrollbar track runs along the window's right edge (see
    // `ScrollViewDemo::track_rect`). At offset zero the thumb sits at the
    // top of the track and is at least `MIN_THUMB_LEN` long, so pressing
    // half that far down the track always lands on it.
    let track_x = scroll_view_track_x(&driver);
    let (track_top, track_bottom) = scroll_view_track_span(&driver);
    let grab_inset = scroll_view_demo::MIN_THUMB_LEN / 2.0;
    driver.dispatch(UiEvent::MouseDown {
        widget: None,
        button: MouseButton::Left,
        position: Point::new(track_x, track_top + grab_inset),
        modifiers: Modifiers::default(),
    });
    let reaction = driver.dispatch(UiEvent::MouseMoved {
        position: Point::new(track_x, track_bottom),
        buttons: quadraui::ButtonMask {
            left: true,
            ..quadraui::ButtonMask::default()
        },
    });
    assert_eq!(
        reaction,
        Reaction::Redraw,
        "dragging the thumb should redraw (window {width}x{height})"
    );
    driver.dispatch(UiEvent::MouseUp {
        widget: None,
        button: MouseButton::Left,
        position: Point::new(track_x, track_bottom),
    });

    assert!(
        first_painted_row(&driver) > 0,
        "dragging the thumb to the bottom should scroll row 0 out of view (window {width}x{height}): {:?}",
        driver.painted_texts()
    );
    assert_eq!(
        last_painted_row(&driver),
        scroll_view_demo::ROW_COUNT - 1,
        "dragging the thumb to the bottom should bring the last row into view (window {width}x{height}): {:?}",
        driver.painted_texts()
    );

    // Dragging the thumb back from its new home at the bottom of the
    // track returns the list to the top.
    driver.dispatch(UiEvent::MouseDown {
        widget: None,
        button: MouseButton::Left,
        position: Point::new(track_x, track_bottom - grab_inset),
        modifiers: Modifiers::default(),
    });
    driver.dispatch(UiEvent::MouseMoved {
        position: Point::new(track_x, track_top),
        buttons: quadraui::ButtonMask {
            left: true,
            ..quadraui::ButtonMask::default()
        },
    });
    driver.dispatch(UiEvent::MouseUp {
        widget: None,
        button: MouseButton::Left,
        position: Point::new(track_x, track_top),
    });
    assert_eq!(
        first_painted_row(&driver),
        0,
        "dragging the thumb back to the top should restore row 0 (window {width}x{height}): {:?}",
        driver.painted_texts()
    );
}

// ─── CanvasApp (gauge): parity with the TUI suite (#1627) ──────────────────
//
// `tests/tui_example_driver.rs`'s `canvas_demo_*` tests already cover this
// behaviourally on TUI; these mirror them on GTK so the gauge has the same
// coverage on both backends before the Canvas v2 op tests below exercise
// the ops GTK's rasteriser gained for #1627.

/// Mirrors `examples/common/canvas_app.rs::CanvasApp::gauge_rect` (private
/// to the example) from the backend's own metrics, never a hardcoded
/// pixel — the same contract the example's own click handler relies on.
fn canvas_app_gauge_rect(driver: &GtkDriver<CanvasApp>) -> quadraui::Rect {
    let viewport = quadraui::Backend::viewport(driver.backend());
    let lh = quadraui::Backend::line_height(driver.backend());
    quadraui::Rect::new(lh, lh * 2.0, (viewport.width - lh * 2.0).max(0.0), lh)
}

#[test]
fn canvas_demo_gtk_paints_the_initial_gauge_label() {
    let driver = GtkDriver::new(CanvasApp::new(), W, H);
    assert!(
        driver.screen_contains("30%"),
        "the gauge should start at 30%: {:?}",
        driver.painted_texts()
    );
}

#[test]
fn canvas_demo_gtk_plus_key_raises_the_value() {
    let mut driver = GtkDriver::new(CanvasApp::new(), W, H);
    driver.type_char('+');
    assert!(
        driver.screen_contains("40%"),
        "'+' should raise the gauge from 30% to 40%: {:?}",
        driver.painted_texts()
    );
}

#[test]
fn canvas_demo_gtk_up_arrow_raises_the_value() {
    let mut driver = GtkDriver::new(CanvasApp::new(), W, H);
    driver.press_named(NamedKey::Up);
    assert!(
        driver.screen_contains("40%"),
        "Up should raise the gauge from 30% to 40%, same as '+': {:?}",
        driver.painted_texts()
    );
}

#[test]
fn canvas_demo_gtk_minus_key_lowers_the_value() {
    let mut driver = GtkDriver::new(CanvasApp::new(), W, H);
    driver.type_char('-');
    assert!(
        driver.screen_contains("20%"),
        "'-' should lower the gauge from 30% to 20%: {:?}",
        driver.painted_texts()
    );
}

#[test]
fn canvas_demo_gtk_value_never_exceeds_100_or_drops_below_0() {
    let mut driver = GtkDriver::new(CanvasApp::new(), W, H);
    for _ in 0..20 {
        driver.type_char('+');
    }
    assert!(
        driver.screen_contains("100%"),
        "repeated '+' should clamp at 100%, not wrap or overflow: {:?}",
        driver.painted_texts()
    );
    for _ in 0..20 {
        driver.type_char('-');
    }
    assert!(
        driver.screen_contains("0%") && !driver.screen_contains("100%"),
        "repeated '-' should clamp at 0%, not underflow: {:?}",
        driver.painted_texts()
    );
}

/// Clicking inside the gauge jumps straight to that position's value. Unlike
/// the TUI twin (a fixed 100-wide cell grid), GTK's gauge rect comes from
/// real backend metrics, so the click positions are derived from
/// `canvas_app_gauge_rect` instead of a hardcoded coordinate.
#[test]
fn canvas_demo_gtk_clicking_the_gauge_jumps_to_that_positions_value() {
    let driver = GtkDriver::new(CanvasApp::new(), W, H);
    let rect = canvas_app_gauge_rect(&driver);
    let mut driver = driver;

    let near_right = rect.x + rect.width - 1.0;
    driver.click(near_right, rect.y + rect.height / 2.0);
    let frac = ((near_right - rect.x) / rect.width).clamp(0.0, 1.0);
    let expected = format!("{}%", (frac * 100.0).round() as u8);
    assert!(
        driver.screen_contains(&expected),
        "clicking near the gauge's right edge should jump close to 100% \
         (expected {expected:?}): {:?}",
        driver.painted_texts()
    );

    let driver = GtkDriver::new(CanvasApp::new(), W, H);
    let rect = canvas_app_gauge_rect(&driver);
    let mut driver = driver;
    let near_left = rect.x + 1.0;
    driver.click(near_left, rect.y + rect.height / 2.0);
    let frac = ((near_left - rect.x) / rect.width).clamp(0.0, 1.0);
    let expected = format!("{}%", (frac * 100.0).round() as u8);
    assert!(
        driver.screen_contains(&expected),
        "clicking near the gauge's left edge should jump close to 0% \
         (expected {expected:?}): {:?}",
        driver.painted_texts()
    );
}

/// A click outside the gauge's own row must not change the value —
/// `CanvasHit::Outside` is a no-op, not a clamped-in-range guess.
#[test]
fn canvas_demo_gtk_clicking_outside_the_gauge_does_not_change_the_value() {
    let driver = GtkDriver::new(CanvasApp::new(), W, H);
    let rect = canvas_app_gauge_rect(&driver);
    let mut driver = driver;
    driver.click(rect.x + rect.width / 2.0, rect.y + rect.height + 40.0);
    assert!(
        driver.screen_contains("30%"),
        "a click outside the gauge's row should leave the value at 30%: {:?}",
        driver.painted_texts()
    );
}

#[test]
fn canvas_demo_gtk_q_exits() {
    let mut driver = GtkDriver::new(CanvasApp::new(), W, H);
    assert!(!driver.exited());
    driver.type_char('q');
    assert!(driver.exited(), "'q' should exit the canvas demo");
}

#[test]
fn canvas_demo_gtk_escape_exits() {
    let mut driver = GtkDriver::new(CanvasApp::new(), W, H);
    driver.press_named(NamedKey::Escape);
    assert!(driver.exited(), "Escape should exit the canvas demo");
}

// ─── CanvasShapesApp: the Canvas v2 op set — real GTK rendering (#1627) ────
//
// `tests/tui_example_driver.rs`'s `canvas_shapes_demo_*` tests already prove
// the whole `draw_primitive` round trip reaches the screen for the new
// op set generically (every op degrades to TUI's braille grid). These check
// *real* pixel colour and glyph runs — the GTK rasteriser actually painting
// each new op (`Polygon` / `Ellipse` / `Arc` / `Bezier` / `DashedLine` /
// `StrokeRect` / `StyledTextRun`), not just a backend-agnostic degrade path.

/// The demo's initial, deterministic bar values — `CanvasShapesApp::new()`.
const SHAPES_VALUES: [f32; 5] = [35.0, 60.0, 45.0, 80.0, 55.0];

/// Mirrors the private geometry `examples/common/canvas_shapes_app.rs`'s
/// `CanvasShapesApp::chart_rect` / `chart_canvas` build, from the backend's
/// own metrics — never a hardcoded pixel.
struct ChartGeometry {
    rect: quadraui::Rect,
    plot_h: f32,
    slot_w: f32,
    bar_w: f32,
    bar_gap: f32,
}

impl ChartGeometry {
    fn new(driver: &GtkDriver<CanvasShapesApp>) -> Self {
        let viewport = quadraui::Backend::viewport(driver.backend());
        let lh = quadraui::Backend::line_height(driver.backend());
        let rect = quadraui::Rect::new(
            lh,
            lh * 2.0,
            (viewport.width - lh * 2.0).max(1.0),
            (viewport.height - lh * 5.0).max(1.0),
        );
        let label_h = (rect.height * 0.15).max(1.0);
        let plot_h = (rect.height - label_h).max(1.0);
        let n = SHAPES_VALUES.len() as f32;
        let slot_w = rect.width / n;
        let bar_w = slot_w * 0.6;
        let bar_gap = (slot_w - bar_w) / 2.0;
        Self {
            rect,
            plot_h,
            slot_w,
            bar_w,
            bar_gap,
        }
    }

    /// Bar `i`'s top-y, in LOCAL (chart-rect-relative) coordinates, for a
    /// given value out of 100.
    fn bar_top_y(&self, value: f32) -> f32 {
        self.plot_h * (1.0 - value.clamp(0.0, 100.0) / 100.0)
    }

    /// Bar `i`'s left edge, in LOCAL coordinates.
    fn bar_x(&self, i: usize) -> f32 {
        self.slot_w * i as f32 + self.bar_gap
    }

    /// LOCAL chart coordinates to absolute screen pixel coordinates.
    fn to_screen(&self, local: Point) -> (i32, i32) {
        (
            (self.rect.x + local.x).round() as i32,
            (self.rect.y + local.y).round() as i32,
        )
    }
}

#[test]
fn canvas_shapes_demo_gtk_paints_the_status_bar_and_initial_labels() {
    let driver = GtkDriver::new(CanvasShapesApp::new(), W, H);
    assert!(
        driver.screen_contains("Canvas v2 shapes demo"),
        "the status bar should name the demo: {:?}",
        driver.painted_texts()
    );
    assert!(
        driver.screen_contains("Mon 35") && driver.screen_contains("Fri 55"),
        "the initial bar values should reach the screen through the \
         StyledTextRun labels: {:?}",
        driver.painted_texts()
    );
}

/// A point inside bar 3's `Polygon` trapezoid fill, a few pixels above the
/// plot's bottom edge — inside the trapezoid for any bar height, and far
/// from the StrokeRect border or any of the three DashedLine gridlines
/// (fixed at 25/50/75% of `plot_h`, never within a few pixels of `plot_h`
/// itself).
#[test]
fn canvas_shapes_demo_gtk_polygon_bar_fill_paints_the_bar_color() {
    let mut driver = GtkDriver::new(CanvasShapesApp::new(), W, H);
    let geo = ChartGeometry::new(&driver);
    let bar_color = (80u8, 160u8, 255u8);

    let x = geo.bar_x(3) + geo.bar_w / 2.0;
    let y = geo.plot_h - 6.0;
    let (sx, sy) = geo.to_screen(Point::new(x, y));

    assert!(
        colors_close(driver.pixel(sx, sy), bar_color, 10),
        "a point inside bar 3's Polygon fill at ({sx}, {sy}) should be the bar colour \
         {bar_color:?}, got {:?}",
        driver.pixel(sx, sy)
    );
}

/// The `Ellipse` peak marker should be the marker colour a few pixels above
/// or below its mathematical centre. The centre itself is also the Bezier
/// trend curve's exact endpoint at that bar (the curve's control points
/// share the endpoint's y, giving it a horizontal tangent there), and the
/// curve paints after the marker — so the dead centre pixel is legitimately
/// the trend colour, not the marker colour. Sampling just off-centre stays
/// inside the marker's radius (`bar_w*0.18`) while clearing the curve.
#[test]
fn canvas_shapes_demo_gtk_ellipse_marker_paints_the_marker_color() {
    let mut driver = GtkDriver::new(CanvasShapesApp::new(), W, H);
    let geo = ChartGeometry::new(&driver);
    let marker_color = (255u8, 210u8, 90u8);

    let x = geo.bar_x(3) + geo.bar_w / 2.0;
    let center_y = geo.bar_top_y(SHAPES_VALUES[3]);
    let mut samples = Vec::new();
    for dy in [-5.0f32, 5.0] {
        let (sx, sy) = geo.to_screen(Point::new(x, center_y + dy));
        samples.push(((sx, sy), driver.pixel(sx, sy)));
    }

    assert!(
        samples
            .iter()
            .any(|&(_, px)| colors_close(px, marker_color, 10)),
        "the Ellipse peak marker near its centre should be the marker colour \
         {marker_color:?}, got {samples:?}"
    );
}

/// Scans the bottom edge of the plot's `StrokeRect` border across the first
/// inter-bar gap (never under a bar's own fill) and a small y band either
/// side of the mathematically-exact edge. The bottom edge sits at
/// `plot_h` (a half-integer local y), which lands a 1px stroke on a single
/// fully-covered pixel row with no antialiasing blend — unlike the top edge
/// at local y=0, which (after adding the chart's integer `rect.y`) always
/// splits 50/50 across two rows and never reaches the pure border colour.
#[test]
fn canvas_shapes_demo_gtk_stroke_rect_paints_a_border() {
    let mut driver = GtkDriver::new(CanvasShapesApp::new(), W, H);
    let geo = ChartGeometry::new(&driver);
    let border_color = (90u8, 90u8, 90u8);

    let gap_x = geo.bar_gap / 2.0;
    let mut samples = Vec::new();
    for dx in 0..(geo.bar_gap as i32).max(1) {
        for dy in -2..=1 {
            let (sx, sy) = geo.to_screen(Point::new(gap_x + dx as f32, geo.plot_h + dy as f32));
            samples.push(driver.pixel(sx, sy));
        }
    }

    assert!(
        samples.iter().any(|&px| colors_close(px, border_color, 10)),
        "the chart's StrokeRect bottom border should be painted somewhere along the \
         scanned band: {samples:?}"
    );
}

/// The middle (50%) `DashedLine` gridline, scanned across its first ~30px —
/// long enough to span several `dash_len=4.0, gap_len=3.0` periods. A real
/// dash shows both the grid colour (dash) and a clearly different colour
/// (gap, plain canvas background) along the same scanline; a solid line
/// would only ever show the grid colour.
///
/// `plot_h * 0.5` is not pixel-aligned, so the nominal row only ever shows a
/// partial antialiased blend of grid colour and background on both "dash"
/// and "gap" pixels. Shifting onto the nearest pixel-aligned row gives dash
/// pixels near-full coverage (differing from `grid_color` by ~10) while gap
/// pixels stay at the plain background (differing by ~40) — cleanly
/// separable at a tolerance in between.
#[test]
fn canvas_shapes_demo_gtk_dashed_line_gridline_has_gaps() {
    let mut driver = GtkDriver::new(CanvasShapesApp::new(), W, H);
    let geo = ChartGeometry::new(&driver);
    let grid_color = (60u8, 60u8, 60u8);

    let y = (geo.plot_h * 0.5).round() - 0.5;
    let mut hit = false;
    let mut miss = false;
    for dx in 0..30 {
        let (sx, sy) = geo.to_screen(Point::new(dx as f32, y));
        let px = driver.pixel(sx, sy);
        if colors_close(px, grid_color, 15) {
            hit = true;
        } else if !colors_close(px, grid_color, 25) {
            miss = true;
        }
    }

    assert!(
        hit,
        "the gridline should paint the grid colour somewhere along its dashes"
    );
    assert!(
        miss,
        "the gridline should leave visible gaps (DashedLine, not a solid Line) \
         somewhere along the scanned span"
    );
}

/// The first `Bezier` trend-curve segment (bar 0's top to bar 1's top) with
/// control points a third of the way along the horizontal span, same as
/// `CanvasShapesApp::chart_canvas` builds them. Its exact midpoint
/// (`t = 0.5`) is the standard cubic Bézier basis at `t = 0.5`:
/// `0.125*from + 0.375*c1 + 0.375*c2 + 0.125*to`.
#[test]
fn canvas_shapes_demo_gtk_bezier_trend_curve_paints_the_trend_color() {
    let mut driver = GtkDriver::new(CanvasShapesApp::new(), W, H);
    let geo = ChartGeometry::new(&driver);
    let trend_color = (255u8, 120u8, 80u8);

    let from = Point::new(
        geo.bar_x(0) + geo.bar_w / 2.0,
        geo.bar_top_y(SHAPES_VALUES[0]),
    );
    let to = Point::new(
        geo.bar_x(1) + geo.bar_w / 2.0,
        geo.bar_top_y(SHAPES_VALUES[1]),
    );
    let dx = (to.x - from.x) / 3.0;
    let c1 = Point::new(from.x + dx, from.y);
    let c2 = Point::new(to.x - dx, to.y);
    let mid = Point::new(
        0.125 * from.x + 0.375 * c1.x + 0.375 * c2.x + 0.125 * to.x,
        0.125 * from.y + 0.375 * c1.y + 0.375 * c2.y + 0.125 * to.y,
    );

    // Scan a small neighbourhood around the exact midpoint: the curve's 2px
    // stroke centred exactly on the analytic path can land the pixel grid's
    // sample a row or column off depending on rounding.
    let mut samples = Vec::new();
    for ddx in -2..=2 {
        for ddy in -2..=2 {
            let (sx, sy) = geo.to_screen(Point::new(mid.x + ddx as f32, mid.y + ddy as f32));
            samples.push(driver.pixel(sx, sy));
        }
    }

    assert!(
        samples.iter().any(|&px| colors_close(px, trend_color, 20)),
        "the Bezier trend curve should pass near its analytic midpoint \
         ({:.1}, {:.1}): {samples:?}",
        mid.x,
        mid.y
    );
}

/// The `Arc` dial's point at the midpoint of its sweep angle, same
/// `start_angle`/`end_angle`/`radius` formula as
/// `CanvasShapesApp::chart_canvas`.
#[test]
fn canvas_shapes_demo_gtk_arc_dial_paints_the_dial_color() {
    let mut driver = GtkDriver::new(CanvasShapesApp::new(), W, H);
    let geo = ChartGeometry::new(&driver);
    let dial_color = (80u8, 220u8, 120u8);

    let avg = SHAPES_VALUES.iter().sum::<f32>() / SHAPES_VALUES.len() as f32;
    let center = Point::new(geo.rect.width - geo.bar_w, geo.bar_w);
    let radius = geo.bar_w * 0.7;
    let start_angle = -std::f32::consts::FRAC_PI_2;
    let end_angle = start_angle + std::f32::consts::PI * (avg.clamp(0.0, 100.0) / 100.0);
    let mid_angle = (start_angle + end_angle) / 2.0;
    let mid = Point::new(
        center.x + radius * mid_angle.cos(),
        center.y + radius * mid_angle.sin(),
    );

    let mut samples = Vec::new();
    for ddx in -2..=2 {
        for ddy in -2..=2 {
            let (sx, sy) = geo.to_screen(Point::new(mid.x + ddx as f32, mid.y + ddy as f32));
            samples.push(driver.pixel(sx, sy));
        }
    }

    assert!(
        samples.iter().any(|&px| colors_close(px, dial_color, 20)),
        "the Arc dial should pass near its analytic midpoint-angle point \
         ({:.1}, {:.1}): {samples:?}",
        mid.x,
        mid.y
    );
}

#[test]
fn canvas_shapes_demo_gtk_r_key_randomizes_the_bar_values() {
    let mut driver = GtkDriver::new(CanvasShapesApp::new(), W, H);
    assert!(driver.screen_contains("Mon 35") && driver.screen_contains("Fri 55"));
    driver.type_char('r');
    assert!(
        !driver.screen_contains("Mon 35") || !driver.screen_contains("Fri 55"),
        "'r' should redraw with new randomized bar values: {:?}",
        driver.painted_texts()
    );
}

#[test]
fn canvas_shapes_demo_gtk_q_exits() {
    let mut driver = GtkDriver::new(CanvasShapesApp::new(), W, H);
    driver.type_char('q');
    assert!(driver.exited(), "'q' should exit the canvas shapes demo");
}

#[test]
fn canvas_shapes_demo_gtk_escape_exits() {
    let mut driver = GtkDriver::new(CanvasShapesApp::new(), W, H);
    driver.press_named(NamedKey::Escape);
    assert!(driver.exited(), "Escape should exit the canvas shapes demo");
}

// ─── Canvas v2 per-op alpha (#1627 done-when (b)) ───────────────────────────
//
// Neither shipped Canvas example uses a translucent `Color` (every op uses
// `Color::rgb`, always `a: 255`), so asserting against them alone would
// never exercise alpha blending. This probe draws two overlapping
// opaque/translucent `DrawOp::Rect`s through one `draw_primitive`
// call and checks the overlap is a genuine blend of the two — the same
// inline-probe pattern `SolidFillVsStatusBarProbe` above established for a
// narrow mechanism check no shipped demo exercises.

const ALPHA_PROBE_BASE: quadraui::Color = quadraui::Color::rgb(20, 20, 200);
const ALPHA_PROBE_TOP: quadraui::Color = quadraui::Color::rgba(200, 20, 20, 128);

struct CanvasAlphaProbe;

impl quadraui::AppLogic for CanvasAlphaProbe {
    type AreaId = ();

    fn render(&self, backend: &mut dyn quadraui::Backend, _area: ()) {
        let rect = quadraui::Rect::new(0.0, 0.0, 60.0, 60.0);
        let canvas = quadraui::Canvas {
            id: WidgetId::new("probe:canvas-alpha"),
            regions: vec![],
            focusable: false,
            ops: vec![
                quadraui::DrawOp::Rect {
                    rect: quadraui::Rect::new(0.0, 0.0, 60.0, 60.0),
                    color: ALPHA_PROBE_BASE,
                },
                quadraui::DrawOp::Rect {
                    rect: quadraui::Rect::new(0.0, 0.0, 60.0, 60.0),
                    color: ALPHA_PROBE_TOP,
                },
            ],
        };
        let _ = quadraui::DrawsPrimitives::draw_primitive(backend, rect, &canvas);
    }

    fn handle(&mut self, _event: UiEvent, _backend: &mut dyn quadraui::Backend) -> Reaction {
        Reaction::Continue
    }
}

/// A second `DrawOp::Rect` with `a < 255` layered over the first must blend
/// with it, not simply overwrite it (ignoring alpha) or leave it untouched
/// (ignoring the top op). Base, top's own RGB, and the true blend are far
/// enough apart in each channel that a 10-tolerance match against either
/// source colour alone is conclusive.
#[test]
fn canvas_v2_rect_op_honours_per_op_alpha_on_gtk() {
    let mut driver = GtkDriver::new(CanvasAlphaProbe, 80, 80);
    let center = driver.pixel(30, 30);

    assert!(
        !colors_close(
            center,
            (ALPHA_PROBE_BASE.r, ALPHA_PROBE_BASE.g, ALPHA_PROBE_BASE.b),
            10
        ),
        "the translucent top rect should visibly change the base colour, not leave it \
         untouched: got {center:?}"
    );
    assert!(
        !colors_close(
            center,
            (ALPHA_PROBE_TOP.r, ALPHA_PROBE_TOP.g, ALPHA_PROBE_TOP.b),
            10
        ),
        "the translucent top rect should blend with the base, not paint its own RGB \
         opaquely (ignoring `a`): got {center:?}"
    );
}

// ─── ChatDemo: a multi-line input paints every line ─────────────────────────

#[test]
fn chat_multi_line_input_paints_every_line() {
    let mut driver = GtkDriver::new(ChatDemo::new(), W, H);

    for c in "first".chars() {
        driver.type_char(c);
    }
    driver.dispatch(UiEvent::KeyPressed {
        key: Key::Named(NamedKey::Enter),
        modifiers: Modifiers {
            shift: true,
            ..Default::default()
        },
        repeat: false,
    });
    for c in "second".chars() {
        driver.type_char(c);
    }
    driver.render();

    let first = driver
        .find_bounds("first")
        .expect("first input line painted");
    let second = driver
        .find_bounds("second")
        .expect("second input line painted");
    assert!(
        second.y > first.y,
        "the second line paints below the first: {first:?} then {second:?}"
    );
}

// ─── TextDisplay: a widened style-override row pitch stays centred and visible ──

/// A style override's `font_size` large enough to widen
/// `TextDisplay`'s row (`resolved_row_pitch` in
/// `src/primitives/text_display.rs`) must still show its line once
/// `measure`'s own answer is used to centre it in a taller slot:
/// `measure` has to report the same widened pitch `layout`/`paint` use,
/// or the row this app assigns from `measure`'s height is too short for
/// the line `layout` actually lays out, and the line is dropped as
/// overflowing its own box.
struct CenteredHeadingApp;

const CENTERED_HEADING_SLOT_W: f32 = 200.0;
const CENTERED_HEADING_SLOT_H: f32 = 240.0;
const CENTERED_HEADING_FONT_SIZE: f32 = 40.0;

impl quadraui::AppLogic for CenteredHeadingApp {
    type AreaId = ();

    fn render(&self, backend: &mut dyn quadraui::Backend, _area: ()) {
        use quadraui::primitive::LayoutCtx;
        use quadraui::{DrawsPrimitives, FontRole, StyleOverride, TextDisplay, TextDisplayLine};

        let td = TextDisplay {
            id: WidgetId::new("heading"),
            lines: vec![TextDisplayLine::plain("Heading")],
            scroll_offset: 0,
            items_window: None,
            auto_scroll: false,
            max_lines: 0,
            has_focus: false,
            title: None,
            show_scrollbar: false,
        };
        let over = StyleOverride::new().font_size(CENTERED_HEADING_FONT_SIZE);

        // Mirrors `DrawsPrimitives::layout_primitive`'s own ctx build
        // (minus the real-glyph measurer, not needed for one short,
        // unwrapped line) so `measure` sees the same metrics `layout`
        // does, with the ambient style override `with_scoped_style`
        // below attaches to both.
        let style = backend.style();
        let ctx = LayoutCtx::new(
            LayoutCtx::resolve_row_height(backend.chrome_line_height(), &style),
            backend.char_width(),
            backend.nerd_fonts_enabled(),
        )
        .with_editor_line_height(backend.line_height())
        .with_chrome_line_height(backend.chrome_line_height())
        .with_chrome_text_line_height(backend.measure_text("M", FontRole::Chrome).1)
        .with_scaled_text_rows(backend.scales_text_rows())
        .with_style_override(&over);

        let avail =
            quadraui::primitive::Size::new(CENTERED_HEADING_SLOT_W, CENTERED_HEADING_SLOT_H);
        let measured = quadraui::Primitive::measure(&td, &ctx, avail)
            .height
            .expect("TextDisplay always reports a height");

        let slot = quadraui::Rect::new(0.0, 0.0, CENTERED_HEADING_SLOT_W, CENTERED_HEADING_SLOT_H);
        let inner = quadraui::Rect::new(
            slot.x,
            slot.y + (slot.height - measured) / 2.0,
            slot.width,
            measured,
        );

        quadraui::with_scoped_style(backend, &over, |backend| {
            backend.draw_primitive(inner, &td);
        });
    }

    fn handle(&mut self, _event: UiEvent, _backend: &mut dyn quadraui::Backend) -> Reaction {
        Reaction::Continue
    }
}

/// The repro this issue describes: a `TextDisplay` with a style
/// override's `font_size` widening its row, centred in a slot taller
/// than one row, paints its line instead of dropping it.
#[test]
fn text_display_with_widened_font_size_row_stays_visible_when_centered() {
    let driver = GtkDriver::new(
        CenteredHeadingApp,
        CENTERED_HEADING_SLOT_W as i32,
        CENTERED_HEADING_SLOT_H as i32,
    );
    assert!(
        driver.screen_contains("Heading"),
        "measure's widened row pitch should keep the centred line on screen, got {:?}",
        driver.painted_texts(),
    );
}

// ── `RowActionTree` per-row buttons, painted on a pixel surface ─────────────
//
// `tree_row_actions_demo` is shared with `tui_example_driver.rs`'s
// `tree_row_actions_demo_shows_a_row_s_action_only_once_hovered` /
// `_v_shows_every_row_s_action` — these mirror the same two scenarios here,
// through GTK's shared pixel painter instead of the TUI cell grid.

/// On startup (default `OnHover` visibility, no hover or selection yet) no
/// row's pin action paints. Hovering a row reveals its own pin button and
/// no other row's; clicking it fires `RowAction`, flips that row's pinned
/// state and leaves every other row untouched.
#[test]
fn gtk_row_action_tree_shows_a_row_s_action_only_once_hovered() {
    // `TreeRowActionsDemo`'s pin icon glyph is the same literal ("📌") in
    // both pinned states (only its ASCII `fallback` differs) — `GtkBackend`
    // defaults `nerd_fonts_enabled` to `true`, so this is the string its
    // icon actually paints, not the "PIN"/"UNPIN" fallback the TUI twin of
    // this test (which defaults nerd fonts off) matches on.
    const PIN_GLYPH: &str = "📌";

    let mut driver = GtkDriver::new(TreeRowActionsDemo::new(), 400, 200);
    assert!(
        !driver.screen_contains(PIN_GLYPH),
        "no row is hovered or selected yet, so no pin button paints: {:?}",
        driver.painted_texts(),
    );

    let (_, main_y) = driver.find("main.rs").expect("main.rs visible");
    driver.mouse_move(5.0, main_y);
    assert!(
        driver.screen_contains(PIN_GLYPH),
        "hovering main.rs reveals its pin button: {:?}",
        driver.painted_texts(),
    );

    let (_, lib_y) = driver.find("lib.rs").expect("lib.rs visible");
    assert!(
        (lib_y - main_y).abs() > 1.0,
        "main.rs and lib.rs must paint on different rows for this check to mean anything"
    );

    let (pin_x, pin_y) = driver
        .find(PIN_GLYPH)
        .expect("main.rs's pin button painted");
    assert!(
        (pin_y - main_y).abs() < 1.0,
        "the pin button paints on main.rs's own row, not lib.rs's"
    );
    driver.click(pin_x, pin_y);

    assert!(
        driver.app().is_pinned(0),
        "clicking the pin button pins main.rs"
    );
    assert!(!driver.app().is_pinned(1), "no other row was touched");
}

/// `v` switches every row's action to `Always`-shown, painting every row's
/// pin button with no hover or selection needed.
#[test]
fn gtk_row_action_tree_v_shows_every_row_s_action() {
    const PIN_GLYPH: &str = "📌";

    let mut driver = GtkDriver::new(TreeRowActionsDemo::new(), 400, 200);
    driver.press(Key::Char('v'));
    assert!(driver.app().always_shown());

    let count = driver
        .painted_texts()
        .iter()
        .filter(|t| **t == PIN_GLYPH)
        .count();
    assert_eq!(
        count,
        5,
        "every one of the demo's 5 rows shows its pin button with Always visibility: {:?}",
        driver.painted_texts(),
    );
}

/// A focused `RowActionTree` with one `Always` action on one row and one
/// `OnHover` action on another — the exact shape #4166 asks for: the
/// `Always` icon paints with no hover at all, the `OnHover` one paints only
/// once its own row is hovered, and a press on either reports
/// `TreeEvent::RowAction` with that row's path and that button's id,
/// never a row click or selection change.
mod row_action_contract {
    use quadraui::{
        AppLogic, Backend, Decoration, DrawsPrimitives, FrameTree, Icon, Reaction, Rect, RowAction,
        RowActionTree, RowActionVisibility, SelectionMode, StyledText, TreeEvent, TreeRow,
        TreeRowActions, TreeStyle, TreeView, UiEvent, WidgetId,
    };
    use std::cell::{Cell, RefCell};

    pub const ALWAYS_ROW: [u16; 1] = [0];
    pub const HOVER_ROW: [u16; 1] = [1];
    pub const ALWAYS_ACTION: &str = "always-act";
    pub const HOVER_ACTION: &str = "hover-act";
    pub const ALWAYS_GLYPH: &str = "★";
    pub const HOVER_GLYPH: &str = "●";

    pub struct RowActionContractApp {
        id: WidgetId,
        tree_rect: Cell<Option<Rect>>,
        last_row_action: RefCell<Option<TreeEvent>>,
        row_clicked: Cell<bool>,
    }

    impl RowActionContractApp {
        pub fn new() -> Self {
            Self {
                id: WidgetId::new("row-action-contract:tree"),
                tree_rect: Cell::new(None),
                last_row_action: RefCell::new(None),
                row_clicked: Cell::new(false),
            }
        }

        pub fn last_row_action(&self) -> Option<TreeEvent> {
            self.last_row_action.borrow().clone()
        }

        pub fn row_clicked(&self) -> bool {
            self.row_clicked.get()
        }

        fn rows(&self) -> Vec<TreeRow> {
            vec![
                TreeRow {
                    path: ALWAYS_ROW.to_vec(),
                    indent: 0,
                    icon: None,
                    text: StyledText::plain("always-row"),
                    badge: None,
                    is_expanded: None,
                    decoration: Decoration::Normal,
                    edit: None,
                },
                TreeRow {
                    path: HOVER_ROW.to_vec(),
                    indent: 0,
                    icon: None,
                    text: StyledText::plain("hover-row"),
                    badge: None,
                    is_expanded: None,
                    decoration: Decoration::Normal,
                    edit: None,
                },
            ]
        }

        fn tree(&self) -> RowActionTree {
            RowActionTree {
                tree: TreeView {
                    id: self.id,
                    rows: self.rows(),
                    selection_mode: SelectionMode::Single,
                    selected_path: None,
                    scroll_offset: 0,
                    items_window: None,
                    scroll_px: None,
                    style: TreeStyle::default(),
                    has_focus: true,
                },
                row_actions: vec![
                    TreeRowActions {
                        path: ALWAYS_ROW.to_vec(),
                        actions: vec![RowAction {
                            id: ALWAYS_ACTION.to_string(),
                            icon: Icon::new(ALWAYS_GLYPH, "ALWAYS"),
                            tooltip: Some("Always shown".to_string()),
                            visibility: RowActionVisibility::Always,
                        }],
                    },
                    TreeRowActions {
                        path: HOVER_ROW.to_vec(),
                        actions: vec![RowAction {
                            id: HOVER_ACTION.to_string(),
                            icon: Icon::new(HOVER_GLYPH, "HOVER"),
                            tooltip: Some("Shown on hover".to_string()),
                            visibility: RowActionVisibility::OnHover,
                        }],
                    },
                ],
            }
        }
    }

    impl Default for RowActionContractApp {
        fn default() -> Self {
            Self::new()
        }
    }

    impl AppLogic for RowActionContractApp {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let vp = backend.viewport();
            let rect = Rect::new(0.0, 0.0, vp.width, vp.height);
            self.tree_rect.set(Some(rect));
            let _ = backend.draw_dyn(rect, &self.tree(), &());
        }

        fn frame_tree(&self, _area: ()) -> FrameTree {
            let mut tree = FrameTree::new();
            if let Some(rect) = self.tree_rect.get() {
                tree.push(self.id, rect, Box::new(self.tree()));
            }
            tree
        }

        fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
            match event {
                UiEvent::Tree(id, tree_event) if id == self.id => match tree_event {
                    TreeEvent::RowAction { .. } => {
                        *self.last_row_action.borrow_mut() = Some(tree_event);
                        Reaction::Redraw
                    }
                    TreeEvent::RowClicked { .. } | TreeEvent::SelectionChanged { .. } => {
                        self.row_clicked.set(true);
                        Reaction::Redraw
                    }
                    _ => Reaction::Continue,
                },
                UiEvent::WindowResized { .. } => Reaction::Redraw,
                _ => Reaction::Continue,
            }
        }
    }
}

use row_action_contract::{
    RowActionContractApp, ALWAYS_ACTION, ALWAYS_GLYPH, ALWAYS_ROW, HOVER_ACTION, HOVER_GLYPH,
    HOVER_ROW,
};

#[test]
fn gtk_row_action_tree_always_action_paints_with_no_hover() {
    let driver = GtkDriver::new(RowActionContractApp::new(), 300, 120);
    assert!(
        driver.screen_contains(ALWAYS_GLYPH),
        "the Always action paints with no hover or selection: {:?}",
        driver.painted_texts(),
    );
    assert!(
        !driver.screen_contains(HOVER_GLYPH),
        "the OnHover action stays hidden with no hover: {:?}",
        driver.painted_texts(),
    );
}

#[test]
fn gtk_row_action_tree_on_hover_action_paints_only_once_hovered() {
    let mut driver = GtkDriver::new(RowActionContractApp::new(), 300, 120);
    let (_, hover_y) = driver.find("hover-row").expect("hover-row painted");
    driver.mouse_move(5.0, hover_y);
    assert!(
        driver.screen_contains(HOVER_GLYPH),
        "hovering hover-row reveals its OnHover action: {:?}",
        driver.painted_texts(),
    );
}

#[test]
fn gtk_row_action_tree_press_on_always_action_reports_row_action_and_no_row_click() {
    let mut driver = GtkDriver::new(RowActionContractApp::new(), 300, 120);
    let (x, y) = driver
        .find(ALWAYS_GLYPH)
        .expect("Always action painted with no hover needed");
    driver.click(x, y);

    assert_eq!(
        driver.app().last_row_action(),
        Some(quadraui::TreeEvent::RowAction {
            path: ALWAYS_ROW.to_vec(),
            action_id: ALWAYS_ACTION.to_string(),
        }),
    );
    assert!(
        !driver.app().row_clicked(),
        "pressing the action button must not also click/select its row"
    );
}

#[test]
fn gtk_row_action_tree_press_on_hover_action_reports_row_action_and_no_row_click() {
    let mut driver = GtkDriver::new(RowActionContractApp::new(), 300, 120);
    let (_, hover_y) = driver.find("hover-row").expect("hover-row painted");
    driver.mouse_move(5.0, hover_y);
    let (x, y) = driver
        .find(HOVER_GLYPH)
        .expect("OnHover action painted once its row is hovered");
    driver.click(x, y);

    assert_eq!(
        driver.app().last_row_action(),
        Some(quadraui::TreeEvent::RowAction {
            path: HOVER_ROW.to_vec(),
            action_id: HOVER_ACTION.to_string(),
        }),
    );
    assert!(
        !driver.app().row_clicked(),
        "pressing the action button must not also click/select its row"
    );
}
