//! End-to-end `TuiDriver` tests for the gallery shell. Drives the real
//! [`GalleryApp`] — the same
//! [`quadraui::ShellApp`] `src/main.rs`'s `tui` arm runs — through the
//! `event → handle → render` path against a headless `TestBackend`, via
//! [`quadraui::tui::testing::driver_with_shell`] (the `ShellApp`
//! integration driver, mirroring `quadraui::tui::shell_runner::run_with_shell`).
//!
//! Assertions use `find()` / `screen_contains()` only — no hardcoded
//! coordinates, per `CLAUDE.md`'s "Every TUI example also ships an
//! automated black-box test" rule.
#![cfg(feature = "tui")]

use quadraui::tui::testing::{driver_with_shell, TuiDriver};
use quadraui::{testing::ConformanceDriver, AppLogic, Backend};

use quadraui_gallery::app::{group_icon, group_panel_id, GROUPS};
use quadraui_gallery::registry::registry;
use quadraui_gallery::GalleryApp;

/// Index of `"Overlays"` in [`GROUPS`] — where `ToastDemo` lives.
/// Resolved from the list rather than hardcoded as `3`, so a future
/// reordering of `GROUPS` doesn't silently break this test's
/// activity-bar click.
fn overlays_group_index() -> usize {
    GROUPS
        .iter()
        .position(|g| *g == "Overlays")
        .expect("GROUPS must include \"Overlays\" while ToastDemo is registered there")
}

/// Click `GROUPS[index]`'s activity-bar item at its real painted bounds,
/// resolved from `ConformanceDriver::inventory()`'s registered zone for
/// [`group_panel_id`] — not a scraped icon glyph. Used by the
/// registry-driven test below, which (unlike the other tests in this
/// file) must visit every group, including ones no demo renders into
/// today, so it can't rely on `driver.find(group_icon(i))` the way those
/// other tests do (a demo registered into `GROUPS[0]` could paint a `"1"`
/// of its own and make that scrape ambiguous).
fn click_group_zone<A: AppLogic>(driver: &mut TuiDriver<A>, index: usize) {
    let (x, y) = activity_item_center(driver, index);
    driver.click(x, y);
}

/// Cell-aligned centre of `GROUPS[index]`'s activity-bar item, resolved
/// from its registered zone — the pointer target the hover tests below
/// move onto and off of.
fn activity_item_center<A: AppLogic>(driver: &mut TuiDriver<A>, index: usize) -> (f32, f32) {
    let id = group_panel_id(index);
    let zone = driver
        .inventory()
        .zones()
        .iter()
        .find(|z| z.id == id)
        .unwrap_or_else(|| panic!("no registered zone for group {index}'s activity-bar item"))
        .bounds;
    (
        (zone.x + zone.width / 2.0).floor(),
        (zone.y + zone.height / 2.0).floor(),
    )
}

/// Cell-aligned centre of the sidebar's content area, from the
/// `app-shell:sidebar-content` zone. Used as an "off the activity bar"
/// pointer target: it is outside `layout.activity_bar_bounds` and
/// outside the main pane, so `GalleryApp::handle_inner` returns
/// `Reaction::Continue` for a `MouseMoved` landing there and only the
/// activity-bar hover diff can escalate the frame.
fn sidebar_content_center<A: AppLogic>(driver: &mut TuiDriver<A>) -> (f32, f32) {
    let sb = driver
        .inventory()
        .zones()
        .iter()
        .find(|z| z.id == quadraui::WidgetId::new("app-shell:sidebar-content"))
        .expect("no registered zone for the sidebar content area")
        .bounds;
    (
        (sb.x + sb.width / 2.0).floor(),
        (sb.y + sb.height / 2.0).floor(),
    )
}

/// Click the sidebar row at `row_in_group` (0-based, in registry order,
/// counting only demos in the currently-active group) by computing its
/// bounds from the registered `app-shell:sidebar-content` zone — not a
/// `driver.find(name)` scrape, which a name that's a substring of
/// another demo's name (e.g. "Zone" inside "Drop Zone") can resolve
/// to the wrong row. Mirrors `GalleryApp::render_content`'s own row
/// layout: one `line_height()`-tall row per demo, top to bottom.
///
/// Panics if the row falls outside the sidebar's painted area.
/// `render_content` stops drawing rows once they would overflow
/// (`if y + lh > sb.y + sb.height { break }`), so a group with more
/// demos than the sidebar has lines would otherwise make this helper a
/// silent no-op: the click would land on blank space, the selection
/// would never change, and a caller whose only check is "didn't panic"
/// would keep passing while exercising the empty-selection screen.
fn click_sidebar_row<A: AppLogic>(driver: &mut TuiDriver<A>, row_in_group: usize) {
    let id = quadraui::WidgetId::new("app-shell:sidebar-content");
    let sb = driver
        .inventory()
        .zones()
        .iter()
        .find(|z| z.id == id)
        .expect("no registered zone for the sidebar content area")
        .bounds;
    let lh = driver.backend().line_height();
    let y = sb.y + row_in_group as f32 * lh;
    assert!(
        y + lh <= sb.y + sb.height,
        "sidebar row {row_in_group} is past the painted sidebar area \
         (rows are {lh} tall, content area is {} tall, fits {} rows) — \
         grow the driver's terminal height or paginate the sidebar",
        sb.height,
        (sb.height / lh) as usize
    );
    driver.click(sb.x + sb.width / 2.0, y + lh / 2.0);
}

/// Navigate to the Overlays group and select the demo at
/// `row_in_group` (registry order: Toast, Tooltip, Dialog, Message
/// Dialog, Help Overlay, Context Menu, Clipboard, File Dialog). Uses
/// [`click_sidebar_row`] rather than `driver.find(name)` — several
/// names in this group (e.g. "Dialog" / "Message Dialog" / "File
/// Dialog") are substrings of each other, which makes a name scrape
/// ambiguous about which row it actually resolves to.
fn select_overlays_demo<A: AppLogic>(driver: &mut TuiDriver<A>, row_in_group: usize) {
    click_group_zone(driver, overlays_group_index());
    click_sidebar_row(driver, row_in_group);
}

/// Click the Overlays activity-bar icon, click the Toast sidebar row,
/// then the Code tab — asserting the demo shows, and the Code tab shows
/// text from `ToastDemo`'s own `// gallery:begin` / `// gallery:end`
/// region.
#[test]
fn navigating_group_then_demo_shows_it_and_its_code_region() {
    let config = GalleryApp::config();
    let mut driver = driver_with_shell(GalleryApp::new(), config, 100, 32);

    // Navigate to whichever `GROUPS` entry has no demo registered yet
    // (resolved from the registry, not hardcoded — a hardcoded group
    // name breaks the instant the next milestone port fills it, exactly
    // as happened to `GROUPS[0]` before this test existed) to exercise
    // the empty-group placeholder. Once every group has at least one
    // demo, this part of the test has nothing left to prove and is
    // skipped rather than failing.
    let registered_groups: Vec<&'static str> = registry().iter().map(|d| d.group()).collect();
    if let Some(empty_group_idx) = GROUPS.iter().position(|g| !registered_groups.contains(g)) {
        click_group_zone(&mut driver, empty_group_idx);
        assert!(
            driver.screen_contains("Select a demo")
                || driver.screen_contains("no demos ported yet"),
            "no demo should be selected in an empty group:\n{}",
            driver.screen()
        );
    }

    // Navigate to the Overlays group.
    let icon = group_icon(overlays_group_index());
    let (x, y) = driver.find(icon).unwrap_or_else(|| {
        panic!(
            "Overlays activity-bar icon ({icon}) should paint:\n{}",
            driver.screen()
        )
    });
    driver.click(x, y);
    assert!(
        driver.screen_contains("Toast"),
        "sidebar should list the Toast demo once Overlays is active:\n{}",
        driver.screen()
    );

    // Select the Toast demo from the sidebar.
    let (x, y) = driver
        .find("Toast")
        .unwrap_or_else(|| panic!("Toast sidebar row should paint:\n{}", driver.screen()));
    driver.click(x, y);
    assert!(
        driver.screen_contains("add severity"),
        "Demo tab should render ToastDemo's own content once selected:\n{}",
        driver.screen()
    );

    // Switch to the Code tab.
    let (x, y) = driver
        .find("Code")
        .unwrap_or_else(|| panic!("Code tab label should paint:\n{}", driver.screen()));
    driver.click(x, y);
    assert!(
        driver.screen_contains("pub struct ToastDemo"),
        "Code tab should show text from ToastDemo's gallery:begin/end region:\n{}",
        driver.screen()
    );
}

/// Hovering an inactive activity-bar icon — with no click, so
/// `GalleryApp::handle` never appends to the (hidden) event log — must
/// still repaint the hover highlight `ShellView` tracks in
/// `hovered_activity_idx`. A plain `MouseMoved` only reaches the host's
/// render loop when `ShellApp::handle` returns `Reaction::Redraw`
/// (`TuiDriver::dispatch` calls `render()` only on `EventOutcome::
/// Redraw`), so this is the regression a `Reaction::Continue`
/// short-circuit over the activity bar would silently reintroduce.
#[test]
fn hovering_an_inactive_activity_bar_icon_repaints_the_highlight() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);

    // Content (`GROUPS[0]`) is active by default, so Chrome's icon is
    // definitely inactive — resolved via the same registered zone
    // `click_group_zone` clicks, not a hardcoded cell.
    let (x, y) = activity_item_center(&mut driver, chrome_group_index());

    let before = driver
        .style_at(x as u16, y as u16)
        .unwrap_or_else(|| panic!("cell at ({x}, {y}) should be on screen"));

    let reaction = driver.dispatch(quadraui::mouse_moved(x, y, quadraui::ButtonMask::default()));
    assert!(
        matches!(reaction, quadraui::Reaction::Redraw),
        "MouseMoved over the activity bar should escalate to Redraw so \
         ShellView's hover-highlight mutation actually gets painted, got \
         {reaction:?}"
    );

    let after = driver
        .style_at(x as u16, y as u16)
        .unwrap_or_else(|| panic!("cell at ({x}, {y}) should be on screen"));
    assert_ne!(
        before.bg,
        after.bg,
        "hovering the Chrome icon should repaint its hover tint:\n{}",
        driver.screen()
    );
}

/// The other end of the same transition: moving the pointer *off* the
/// activity bar clears `ShellView::hovered_activity_idx`, and that frame
/// has to be painted too or the icon stays visibly highlighted with the
/// pointer somewhere else entirely. The off-bar target is the sidebar,
/// where a `MouseMoved` is outside the main pane, so `handle_inner`
/// returns `Reaction::Continue` and only the hover diff can escalate it.
#[test]
fn moving_off_the_activity_bar_repaints_to_clear_the_highlight() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);

    let (x, y) = activity_item_center(&mut driver, chrome_group_index());
    let (sx, sy) = sidebar_content_center(&mut driver);

    let unhovered = driver
        .style_at(x as u16, y as u16)
        .unwrap_or_else(|| panic!("cell at ({x}, {y}) should be on screen"));

    driver.dispatch(quadraui::mouse_moved(x, y, quadraui::ButtonMask::default()));
    let hovered = driver
        .style_at(x as u16, y as u16)
        .unwrap_or_else(|| panic!("cell at ({x}, {y}) should be on screen"));
    assert_ne!(
        unhovered.bg, hovered.bg,
        "precondition: hovering the Chrome icon must tint it"
    );

    let reaction = driver.dispatch(quadraui::mouse_moved(
        sx,
        sy,
        quadraui::ButtonMask::default(),
    ));
    assert!(
        matches!(reaction, quadraui::Reaction::Redraw),
        "MouseMoved leaving the activity bar should escalate to Redraw so the \
         highlight ShellView just cleared actually gets repainted, got {reaction:?}"
    );

    let cleared = driver
        .style_at(x as u16, y as u16)
        .unwrap_or_else(|| panic!("cell at ({x}, {y}) should be on screen"));
    assert_eq!(
        unhovered.bg,
        cleared.bg,
        "the Chrome icon should be back to its unhovered tint once the pointer \
         has left the activity bar:\n{}",
        driver.screen()
    );
}

/// A `MouseMoved` that neither enters nor leaves the activity bar leaves
/// the shell's hover index untouched, so it must *not* cost a frame —
/// the event log never records `MouseMoved`, so there is nothing new to
/// paint. Pins the `Reaction::Continue` short-circuit the pointer-spam
/// filter depends on.
#[test]
fn moving_within_the_sidebar_does_not_force_a_repaint() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);

    let (sx, sy) = sidebar_content_center(&mut driver);
    driver.dispatch(quadraui::mouse_moved(
        sx,
        sy,
        quadraui::ButtonMask::default(),
    ));

    let reaction = driver.dispatch(quadraui::mouse_moved(
        sx + 1.0,
        sy,
        quadraui::ButtonMask::default(),
    ));
    assert!(
        matches!(reaction, quadraui::Reaction::Continue),
        "MouseMoved with no activity-bar hover change should stay Continue, got {reaction:?}"
    );
}

/// Same navigation as above, but to the Data tab — asserting it shows
/// the active variant's primitive(s) as pretty JSON.
#[test]
fn data_tab_shows_the_primitive_as_json() {
    let config = GalleryApp::config();
    let mut driver = driver_with_shell(GalleryApp::new(), config, 100, 32);

    let icon = group_icon(overlays_group_index());
    let (x, y) = driver.find(icon).expect("Overlays icon should paint");
    driver.click(x, y);
    let (x, y) = driver
        .find("Toast")
        .expect("Toast sidebar row should paint");
    driver.click(x, y);

    let (x, y) = driver.find("Data").expect("Data tab label should paint");
    driver.click(x, y);

    let screen = driver.screen();
    // `ToastDemo::data` serialises its `ToastOverlay`, whose `id` field
    // is the literal string below — present in the JSON regardless of
    // how serde_json wraps whitespace/quoting across cells.
    assert!(
        screen.contains("gallery-toast-stack") || screen.contains("toast-stack"),
        "Data tab should show the ToastOverlay's JSON (looking for its id):\n{screen}"
    );
    assert!(
        screen.contains("severity") || screen.contains("Info"),
        "Data tab's JSON should include the seeded toast's fields:\n{screen}"
    );
}

/// Clicking a demo widget (here: the Toast demo's own dismiss glyph)
/// appends to the bottom-panel event log.
#[test]
fn clicking_a_demo_widget_appends_to_the_event_log() {
    let config = GalleryApp::config();
    let mut driver = driver_with_shell(GalleryApp::new(), config, 100, 32);

    let icon = group_icon(overlays_group_index());
    let (x, y) = driver.find(icon).expect("Overlays icon should paint");
    driver.click(x, y);
    let (x, y) = driver
        .find("Toast")
        .expect("Toast sidebar row should paint");
    driver.click(x, y);

    // The event log is hidden by default — `Ctrl+J` (VS Code's own
    // "toggle panel" binding) shows it so its entries are actually on
    // screen for the assertions below.
    driver.ctrl_char('j');

    let before = driver.screen();
    let before_log_lines = before.matches("MouseDown").count();
    assert!(
        before.contains("Welcome"),
        "ToastDemo seeds a Welcome toast:\n{before}"
    );

    // The seeded "Welcome" toast's title row ends in its dismiss `×`; the
    // box may be wider than the title (it grows to fit the body), so the
    // glyph is the first `×` to the right of the title on that same row.
    // `×` alone would also match the demo's own decorative hint text
    // ("click ×=dismiss") higher up the screen, so anchor on the title row
    // rather than `find("×")`'s first match.
    let title = driver
        .find_bounds("Welcome")
        .unwrap_or_else(|| panic!("toast title should paint:\n{before}"));
    let title_end = (title.x + title.width) as usize;
    let dismiss_col = driver
        .styled_row(title.y as u16)
        .iter()
        .enumerate()
        .skip(title_end)
        .find(|(_, (ch, _))| *ch == '\u{d7}')
        .map(|(x, _)| x)
        .unwrap_or_else(|| panic!("toast title row should end in a dismiss glyph:\n{before}"));
    let dismiss_x = dismiss_col as f32 + 0.5;
    let dismiss_y = title.y + title.height / 2.0;
    driver.click(dismiss_x, dismiss_y);

    let after = driver.screen();
    let after_log_lines = after.matches("MouseDown").count();
    assert!(
        after_log_lines > before_log_lines,
        "clicking the dismiss glyph should append a MouseDown entry to the event log:\n{after}"
    );
    assert!(
        !after.contains("Welcome"),
        "clicking the real dismiss glyph should also remove the toast, proving the click \
         reached ToastDemo (not just the hint text above it):\n{after}"
    );
}

/// Keying a demo widget (pressing `1` to add an Info toast) also appends
/// to the event log, and the new toast actually renders.
#[test]
fn keying_a_demo_widget_appends_to_the_event_log() {
    let config = GalleryApp::config();
    let mut driver = driver_with_shell(GalleryApp::new(), config, 100, 32);

    let icon = group_icon(overlays_group_index());
    let (x, y) = driver.find(icon).expect("Overlays icon should paint");
    driver.click(x, y);
    let (x, y) = driver
        .find("Toast")
        .expect("Toast sidebar row should paint");
    driver.click(x, y);

    // The event log is hidden by default — `Ctrl+J` (VS Code's own
    // "toggle panel" binding) shows it so its entries are actually on
    // screen for the assertions below.
    driver.ctrl_char('j');

    let before = driver.screen();
    let before_key_lines = before.matches("KeyPressed").count();

    driver.type_char('1');

    let after = driver.screen();
    let after_key_lines = after.matches("KeyPressed").count();
    assert!(
        after_key_lines > before_key_lines,
        "typing '1' should append a KeyPressed entry to the event log:\n{after}"
    );
    assert!(
        after.contains("Info notification"),
        "typing '1' should forward to ToastDemo and add an Info toast:\n{after}"
    );
}

/// Table-driven acceptance test over the whole registry: every registered
/// demo renders without panicking, and its Code region
/// (the text between its `// gallery:begin` / `// gallery:end` markers)
/// is non-empty. Port issues get this coverage for free by appending to
/// `registry::registry`.
#[test]
fn every_registered_demo_renders_and_has_a_non_empty_code_region() {
    // Rows within a group paint in registry order (`GalleryApp::
    // demos_in_active_group` is a plain filter, order-preserving), so
    // this running per-group counter reproduces the exact 0-based row
    // index `click_sidebar_row` needs without a second `registry()` call.
    let mut row_in_group: std::collections::HashMap<&'static str, usize> =
        std::collections::HashMap::new();
    for demo in registry() {
        let source = demo.source();
        assert!(
            !source.trim().is_empty(),
            "{}'s Code region (gallery:begin/gallery:end) must not be empty",
            demo.name()
        );

        // Driving each demo through the real gallery shell (rather than
        // calling `Demo::render` directly) exercises the exact code path
        // a user reaches: group switch → sidebar select → render. Group
        // navigation clicks the activity-bar item's real zone bounds
        // (via `ConformanceDriver::inventory()`), not a scraped icon
        // glyph — `group_icon`'s plain digits are only collision-free
        // with a group's own rendered content by accident of timing (see
        // that constant's doc), and this test is exactly the one that
        // will one day register a demo into `GROUPS[0]` and make a
        // digit-scraping click land on the wrong element. The sidebar
        // row is selected the same way — by its position in the sidebar
        // content area, not a `find(name)` scrape, since one demo's name
        // can be a substring of another's (e.g. "Zone" inside "Drop
        // Zone").
        let config = GalleryApp::config();
        let mut driver = driver_with_shell(GalleryApp::new(), config, 100, 32);
        let group_idx = GROUPS
            .iter()
            .position(|g| *g == demo.group())
            .unwrap_or_else(|| {
                panic!(
                    "{}'s group {:?} is not one of GROUPS",
                    demo.name(),
                    demo.group()
                )
            });
        // `GalleryApp::new()` already starts on `GROUPS[0]` — clicking
        // that *same* activity-bar icon again would hit `ShellView`'s
        // "click the already-active icon to hide the sidebar" toggle
        // (quadraui's `app_shell.rs`), collapsing the very sidebar the
        // next line needs to click into. Only click the icon when this
        // demo's group isn't already the default active one.
        if group_idx != 0 {
            click_group_zone(&mut driver, group_idx);
        }
        let row = row_in_group.entry(demo.group()).or_insert(0);
        click_sidebar_row(&mut driver, *row);
        *row += 1;
        // Render already happened inside `click` (it redraws on every
        // dispatched event), but "didn't panic" alone would also pass if
        // the click missed its row and left nothing selected. Assert the
        // selection actually took: with `selected == None`,
        // `render_content` paints the "Select a demo from the sidebar"
        // placeholder instead of ever calling `Demo::render`, so its
        // absence is what proves this demo was driven through the shell.
        let demo_screen = driver.screen();
        assert!(
            !demo_screen.contains("Select a demo from the sidebar"),
            "clicking {}'s sidebar row should select it, but the main pane \
             still shows the empty-selection placeholder:\n{demo_screen}",
            demo.name()
        );

        // The Code tab must show this demo's own gallery region — a
        // second, demo-specific check that the right row got selected
        // (not merely *some* row). Compares against the region's first
        // non-blank line, trimmed, since the pane wraps and indents.
        if let Some((x, y)) = driver.find("Code") {
            driver.click(x, y);
            let first_line = source
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .expect("a non-empty Code region must have a non-blank line");
            let code_screen = driver.screen();
            assert!(
                code_screen.contains(first_line),
                "Code tab for {} should show the first line of its own \
                 gallery region ({first_line:?}):\n{code_screen}",
                demo.name()
            );
        }

        // The Data tab must also render without panicking.
        if let Some((x, y)) = driver.find("Data") {
            driver.click(x, y);
        }
        let _ = driver.screen();
    }
}

// ── Layout & chrome demos — targeted interaction tests ────────────────────

/// Index of `"Chrome"` in [`GROUPS`] — where every Layout & chrome demo
/// lives.
fn chrome_group_index() -> usize {
    GROUPS
        .iter()
        .position(|g| *g == "Chrome")
        .expect("GROUPS must include \"Chrome\"")
}

/// Navigate to the Chrome group and select the demo named `name` from
/// the sidebar.
fn select_chrome_demo<A: AppLogic>(driver: &mut TuiDriver<A>, name: &str) {
    click_group_zone(driver, chrome_group_index());
    let (x, y) = driver
        .find(name)
        .unwrap_or_else(|| panic!("{name} sidebar row should paint:\n{}", driver.screen()));
    driver.click(x, y);
}

/// Clicking a Toolbar action button (Filter) toggles it and the hint
/// line reflects the new state.
#[test]
fn toolbar_filter_click_updates_the_hint_line() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 160, 32);
    select_chrome_demo(&mut driver, "Toolbar");
    assert!(driver.screen_contains("Tab to focus"));

    let (x, y) = driver
        .find("Filter")
        .unwrap_or_else(|| panic!("Filter button should paint:\n{}", driver.screen()));
    // A full press+release cycle, not a bare `click()` (`MouseDown`
    // only) — `ToolbarDemo::dispatch` fires on `MouseUp`, matching the
    // release-on-the-same-button click contract every quadraui toolbar
    // follows (see `quadraui/tests/tui_example_driver.rs`'s
    // `toolbar_press_release_on_filter_toggles_is_active_state`).
    driver.mouse_down(x, y);
    driver.mouse_up(x, y);

    assert!(
        driver.screen_contains("Filter on"),
        "clicking Filter should flip it on and update the hint line:\n{}",
        driver.screen()
    );
}

/// Clicking the third segment ("Columns") of the Toolbar demo's exclusive
/// view-mode group reports `ToolbarEvent::GroupSelected` through
/// `ToolbarDemo::dispatch` (visible as the hint line switching to
/// "View: Columns") and the next frame paints that segment with the
/// active fill (`theme.selected_bg`) — the same fill "Icons" (the
/// default-active segment) starts with, now moved off it.
///
/// 220 columns, not the 160 the sibling test above uses: this test looks
/// for the groups' *label* text ("Icons"/"Columns"), which only paints at
/// `GroupDegradeTier::Full`. Narrower than this and
/// the toolbar's cell layout drops to icon-only glyphs instead —
/// correct behaviour (the whole point of the degrade ladder), just not
/// what this test is asserting against.
#[test]
fn toolbar_group_third_segment_click_emits_group_selected_and_paints_it_active() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 220, 32);
    select_chrome_demo(&mut driver, "Toolbar");
    assert!(driver.screen_contains("Tab to focus"));

    let active_bg = quadraui::tui::ratatui_color(driver.backend().theme().selected_bg);
    let icons_bounds = driver
        .find_bounds("Icons")
        .unwrap_or_else(|| panic!("Icons segment should paint:\n{}", driver.screen()));
    assert_eq!(
        driver
            .style_at(icons_bounds.x as u16, icons_bounds.y as u16)
            .map(|s| s.bg),
        Some(active_bg),
        "the default-active \"Icons\" segment should start filled with the active bg"
    );

    let (x, y) = driver
        .find("Columns")
        .unwrap_or_else(|| panic!("Columns segment should paint:\n{}", driver.screen()));
    driver.mouse_down(x, y);
    driver.mouse_up(x, y);

    assert!(
        driver.screen_contains("View: Columns"),
        "clicking the third segment should report GroupSelected and update the hint line:\n{}",
        driver.screen()
    );

    let columns_bounds = driver
        .find_bounds("Columns")
        .unwrap_or_else(|| panic!("Columns segment should still paint:\n{}", driver.screen()));
    assert_eq!(
        driver
            .style_at(columns_bounds.x as u16, columns_bounds.y as u16)
            .map(|s| s.bg),
        Some(active_bg),
        "the now-active \"Columns\" segment should paint with the active bg"
    );
    let icons_bounds_after = driver
        .find_bounds("Icons")
        .unwrap_or_else(|| panic!("Icons segment should still paint:\n{}", driver.screen()));
    assert_ne!(
        driver
            .style_at(icons_bounds_after.x as u16, icons_bounds_after.y as u16)
            .map(|s| s.bg),
        Some(active_bg),
        "\"Icons\" should lose the active fill once \"Columns\" becomes active"
    );
}

/// Variant 4 ("Finder-style")'s embedded `Field` search box: Tab walks
/// focus off the two non-`Action` groups straight onto the `MenuButton`
/// and then the `Field`, typing there edits the field in place, Escape
/// clears it, and a direct click on the `MenuButton` reports its own
/// painted anchor rect — end to end through `ToolbarDemo::handle`, not
/// just the primitive's own layout/paint (that's `quadraui`'s own
/// `primitives::toolbar` test suite's job).
#[test]
fn toolbar_finder_style_field_focus_edit_and_menu_button_anchor() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 160, 32);
    select_chrome_demo(&mut driver, "Toolbar");

    let (vx, vy) = driver.find("Finder-style").unwrap_or_else(|| {
        panic!(
            "\"Finder-style\" variant tab should paint:\n{}",
            driver.screen()
        )
    });
    driver.click(vx, vy);
    assert!(
        driver.screen_contains("Search"),
        "the Field's placeholder should paint once Finder-style is selected:\n{}",
        driver.screen()
    );

    // Cold start: Tab past the nav/view `Group`s (neither is a focus
    // stop) straight onto the `MenuButton`.
    driver.press_named(quadraui::NamedKey::Tab);
    assert!(
        driver.screen_contains("Action"),
        "the MenuButton's label should paint:\n{}",
        driver.screen()
    );

    // Tab again onto the `Field` and type into it.
    driver.press_named(quadraui::NamedKey::Tab);
    driver.type_char('h');
    driver.type_char('i');
    assert!(
        driver.screen_contains("hi"),
        "typing while the Field has focus should edit its value:\n{}",
        driver.screen()
    );

    // Escape clears it.
    driver.press_named(quadraui::NamedKey::Escape);
    assert!(
        !driver.screen_contains("hi"),
        "Escape should clear the Field's value:\n{}",
        driver.screen()
    );

    // Tab out, back onto the `MenuButton`.
    driver.press_named(quadraui::NamedKey::BackTab);
    assert!(
        driver.screen_contains("Action"),
        "Shift-Tab should move focus back onto the MenuButton:\n{}",
        driver.screen()
    );

    // A direct click on the MenuButton (not via Tab) reports its own
    // painted anchor rect in the hint line.
    let (mx, my) = driver
        .find("Action")
        .unwrap_or_else(|| panic!("MenuButton label should paint:\n{}", driver.screen()));
    driver.mouse_down(mx, my);
    driver.mouse_up(mx, my);
    assert!(
        driver.screen_contains("Action menu anchor:"),
        "clicking the MenuButton should report its anchor rect in the hint line:\n{}",
        driver.screen()
    );
}

/// Clicking the second Activity Bar icon activates it — visible on the
/// Data tab as the `last_action` field recording the newly-activated item.
/// Before the click `last_action` is `"ready"`, so this cannot pass without
/// the click actually driving `ActivityBarDemo::activate`.
#[test]
fn activity_bar_click_activates_the_item() {
    // Tall enough that the Data tab's full `ActivityBar` JSON (3 items,
    // ~30 lines) fits without the Demo-tab text clipping cutting off the
    // activated item before it ever paints.
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 60);
    select_chrome_demo(&mut driver, "Activity Bar");

    let (dx, dy) = driver.find("Data").expect("Data tab label should paint");
    driver.click(dx, dy);
    // Pin the key as well as the value: a bare `"ready"` would match any
    // field in the payload that happens to hold that string.
    assert!(
        driver.screen_contains("\"last_action\": \"ready\""),
        "last_action should start as \"ready\" before any click:\n{}",
        driver.screen()
    );

    let (gx, gy) = driver.find("Demo").expect("Demo tab label should paint");
    driver.click(gx, gy);
    let (x, y) = driver.find("G").unwrap_or_else(|| {
        panic!(
            "'G' (Source Control icon) should paint:\n{}",
            driver.screen()
        )
    });
    driver.click(x, y);

    let (dx, dy) = driver.find("Data").expect("Data tab label should paint");
    driver.click(dx, dy);
    let screen = driver.screen();
    assert!(
        screen.contains("activated: Source Control"),
        "Data tab should show the activated item in last_action:\n{screen}"
    );
}

/// Clicking the "lib.rs" tab on the Tab Bar "Chrome frame" variant
/// activates it — visible on the Data tab as `chrome_action` recording the
/// activation. Before the click `chrome_action` is `"ready"`, so this
/// cannot pass without the click actually driving `TabBarDemo::activate_chrome_tab`.
#[test]
fn tab_bar_chrome_click_activates_the_clicked_tab() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_chrome_demo(&mut driver, "Tab Bar");
    assert!(driver.screen_contains("main.rs"));

    let (dx, dy) = driver.find("Data").expect("Data tab label should paint");
    driver.click(dx, dy);
    // Pin the key as well as the value, as above.
    assert!(
        driver.screen_contains("\"chrome_action\": \"ready\""),
        "chrome_action should start as \"ready\" before any click:\n{}",
        driver.screen()
    );

    let (cx, cy) = driver.find("Demo").expect("Demo tab label should paint");
    driver.click(cx, cy);
    let (x, y) = driver
        .find("lib.rs")
        .unwrap_or_else(|| panic!("lib.rs tab should paint:\n{}", driver.screen()));
    driver.click(x, y);

    let (dx, dy) = driver.find("Data").expect("Data tab label should paint");
    driver.click(dx, dy);
    let screen = driver.screen();
    assert!(
        screen.contains("activated lib.rs"),
        "Data tab should show lib.rs as the activated tab in chrome_action:\n{screen}"
    );
}

/// Clicking a Window Control button updates the status line with the
/// `ServiceResult` outcome.
#[test]
fn window_control_click_shows_a_result_in_the_status_line() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_chrome_demo(&mut driver, "Window Control");

    let (x, y) = driver
        .find("Set Title")
        .unwrap_or_else(|| panic!("Set Title button should paint:\n{}", driver.screen()));
    driver.click(x, y);

    assert!(
        driver.screen_contains("set_title"),
        "clicking Set Title should show the set_title ServiceResult:\n{}",
        driver.screen()
    );
}

/// Pressing `o` on the Workspace demo opens the next backlog document,
/// growing the tab strip and updating the event log.
#[test]
fn workspace_open_key_adds_a_document() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_chrome_demo(&mut driver, "Workspace");
    assert!(driver.screen_contains("alpha"));

    driver.type_char('o');

    assert!(
        driver.screen_contains("delta-doc") || driver.screen_contains("opened"),
        "pressing 'o' should open the next backlog document:\n{}",
        driver.screen()
    );
}

/// `click_sidebar_row` must refuse a row the sidebar never painted
/// rather than clicking blank space. Guards the guard: without the
/// bounds assertion this returns normally, the selection stays empty,
/// and every caller whose check is "didn't panic" keeps passing while
/// driving nothing.
#[test]
#[should_panic(expected = "past the painted sidebar area")]
fn click_sidebar_row_panics_on_a_row_the_sidebar_never_painted() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    click_group_zone(&mut driver, chrome_group_index());
    click_sidebar_row(&mut driver, 9_999);
}

// ── Input & forms demos — targeted interaction tests ──────────────────────

/// Select the demo named `name` from the sidebar. Unlike
/// `select_chrome_demo`, this does **not** click the Content group's own
/// activity-bar icon first: `GalleryApp::new()` already starts on
/// `GROUPS[0]` ("Content"), and `ShellView` toggles (hides) the sidebar
/// when the *already-active* icon is clicked again — clicking it here
/// would collapse the sidebar these tests need to click into, rather
/// than re-selecting it.
fn select_content_demo<A: AppLogic>(driver: &mut TuiDriver<A>, name: &str) {
    let (x, y) = driver
        .find(name)
        .unwrap_or_else(|| panic!("{name} sidebar row should paint:\n{}", driver.screen()));
    driver.click(x, y);
}

/// Typing a character into the "Empty" `TextInput` variant inserts it —
/// proves the click→type→render round trip, not just that the primitive
/// paints a placeholder.
#[test]
fn text_input_typing_inserts_the_character() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_content_demo(&mut driver, "Text Input");
    assert!(driver.screen_contains("Type something"));

    driver.type_char('~');

    assert!(
        driver.screen_contains("~"),
        "typing '~' should insert it into the empty buffer:\n{}",
        driver.screen()
    );
}

/// Pressing Tab moves the `Focus` demo's status-bar echo from the left
/// list to the right one.
#[test]
fn focus_tab_key_moves_the_focus_echo() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_content_demo(&mut driver, "Focus");
    assert!(driver.screen_contains("focus: gallery:focus:left"));

    driver.press_named(quadraui::NamedKey::Tab);

    assert!(
        driver.screen_contains("focus: gallery:focus:right"),
        "Tab should move the focus echo from left to right:\n{}",
        driver.screen()
    );
}

/// Clicking the Find & Replace panel's chevron flips `show_replace`,
/// visible on the Data tab.
#[test]
fn find_replace_chevron_click_toggles_show_replace() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_content_demo(&mut driver, "Find & Replace");

    // `FindReplaceDemo::new` starts with `show_replace: true`, so the
    // chevron paints collapsed (▼).
    let (x, y) = driver
        .find("▼")
        .unwrap_or_else(|| panic!("chevron glyph should paint:\n{}", driver.screen()));

    // The panel anchors inside the demo's own editor area, not the
    // window's top-left — relative to two other already-painted
    // anchors rather than a hardcoded coordinate: strictly right of the
    // sidebar row (the editor area starts after the sidebar) and
    // strictly below the Demo/Code/Data tab strip (the editor area
    // starts below it). A `group_bounds` that collapsed back to
    // `(0, 0)`-relative would paint the chevron over the sidebar
    // instead.
    let (sidebar_x, _) = driver
        .find("Find & Replace")
        .expect("Find & Replace sidebar row should still paint, selected");
    let (_, tab_y) = driver.find("Data").expect("Data tab label should paint");
    assert!(
        x > sidebar_x,
        "chevron at x={x} should be right of the sidebar row at x={sidebar_x}:\n{}",
        driver.screen()
    );
    assert!(
        y > tab_y,
        "chevron at y={y} should be below the tab strip at y={tab_y}:\n{}",
        driver.screen()
    );

    driver.click(x, y);

    let (dx, dy) = driver.find("Data").expect("Data tab label should paint");
    driver.click(dx, dy);
    assert!(
        driver.screen_contains("\"show_replace\": false"),
        "clicking the chevron should flip show_replace to false:\n{}",
        driver.screen()
    );
}

/// Switching the dual-mode palette to Input mode, typing a branch name
/// and pressing Enter creates and switches to it.
#[test]
fn palette_text_confirmed_creates_a_branch() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_content_demo(&mut driver, "Command Palette");
    assert!(driver.screen_contains("Switch Branch"));

    driver.press_named(quadraui::NamedKey::Tab);
    for c in "my-new-branch".chars() {
        driver.type_char(c);
    }
    driver.press_named(quadraui::NamedKey::Enter);

    assert!(
        driver.screen_contains("my-new-branch"),
        "confirming a typed branch name should switch to it:\n{}",
        driver.screen()
    );
}

/// Pressing Escape on the "Choose folder" variant cancels the picker —
/// visible on the Data tab's `confirmed` field.
#[test]
fn file_picker_escape_cancels_the_folder_picker() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_content_demo(&mut driver, "File Picker");

    let (x, y) = driver
        .find("Choose folder")
        .expect("variant picker should list \"Choose folder\"");
    driver.click(x, y);

    driver.press_named(quadraui::NamedKey::Escape);

    let (dx, dy) = driver.find("Data").expect("Data tab label should paint");
    driver.click(dx, dy);
    assert!(
        driver.screen_contains("Dismissed"),
        "Escape should cancel the folder picker:\n{}",
        driver.screen()
    );
}

/// Switching the "Caret Shape" demo's variant calls
/// `Backend::set_caret_shape` exactly once per actual shape change — the
/// counter in the status line only advances on a real change, never on
/// every repaint.
#[test]
fn caret_shape_variant_switch_calls_set_caret_shape_once() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_content_demo(&mut driver, "Caret Shape");
    assert!(driver.screen_contains("calls: 1"));

    // Re-rendering the same (default) variant must not bump the count —
    // force an unrelated redraw via a harmless key.
    driver.press_named(quadraui::NamedKey::Left);
    assert!(driver.screen_contains("calls: 1"));

    let (x, y) = driver
        .find("Insert (Bar)")
        .expect("variant picker should list \"Insert (Bar)\"");
    driver.click(x, y);
    assert!(
        driver.screen_contains("calls: 2"),
        "switching to a different shape should bump the call count:\n{}",
        driver.screen()
    );
}

/// Dragging across the "Text Selection" demo's content, then Ctrl-C,
/// copies the selected lines — the runner-owned selection pipeline
/// reached through nothing but `register_text_region`.
#[test]
fn text_selection_drag_then_ctrl_c_copies() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_content_demo(&mut driver, "Text Selection");
    assert!(driver.screen_contains("quick brown fox"));

    let region = driver
        .find_bounds("quick brown fox")
        .expect("first content row should paint");
    let y = region.y + region.height / 2.0;
    driver.drag(region.x, y, region.x + region.width, y);
    driver.ctrl_char('c');

    assert!(
        driver.screen_contains("Copied:"),
        "Ctrl-C after a drag-select should copy and show a preview:\n{}",
        driver.screen()
    );
}

/// Clicking the "Aa" (case-sensitive) toggle on the `Form` demo's
/// "Search & replace" variant flips it off — proves
/// the form's widget-contract layout routes the click to the
/// toggle it actually landed on, not just that the form paints.
#[test]
fn form_toggle_click_updates_the_status_line() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_content_demo(&mut driver, "Form");

    let (vx, vy) = driver
        .find("Search & replace")
        .expect("variant picker should list \"Search & replace\"");
    driver.click(vx, vy);
    assert!(driver.screen_contains("Aa"));

    let (x, y) = driver
        .find("Aa")
        .unwrap_or_else(|| panic!("case-sensitive toggle should paint:\n{}", driver.screen()));
    driver.click(x, y);

    assert!(
        driver.screen_contains("last: case=false"),
        "clicking the Aa toggle should flip case_sensitive and show it in the status line:\n{}",
        driver.screen()
    );
}

/// Pressing Tab on the `Form` demo's "Search & replace" variant advances
/// the `FocusTree` from the search field to the toggle group — proves
/// Tab/Shift+Tab actually drives `FocusTree::focus_next`, not just that it
/// exists on the struct.
#[test]
fn form_tab_key_advances_the_focus_tree() {
    // Tall enough that the Data tab's full `Form` JSON (4 fields, deeply
    // nested `FieldKind` payloads) fits before `focused_field` — which
    // serialises right after the `fields` array — scrolls out of view.
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 220);
    select_content_demo(&mut driver, "Form");

    let (vx, vy) = driver
        .find("Search & replace")
        .expect("variant picker should list \"Search & replace\"");
    driver.click(vx, vy);

    driver.press_named(quadraui::NamedKey::Tab);

    let (dx, dy) = driver.find("Data").expect("Data tab label should paint");
    driver.click(dx, dy);
    assert!(
        driver.screen_contains("\"focused_field\": \"toggles\""),
        "Tab should advance the FocusTree from search to toggles:\n{}",
        driver.screen()
    );
}

// ── Text & content demos — targeted interaction tests ──────────────────────

/// Pressing `f` on the `Markdown` demo's default ("Popup") variant
/// toggles its font role, visible on the Data tab.
#[test]
fn markdown_f_key_toggles_the_font_role() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_content_demo(&mut driver, "Markdown");

    let (dx, dy) = driver.find("Data").expect("Data tab label should paint");
    driver.click(dx, dy);
    assert!(
        driver.screen_contains("\"font_role\": \"Chrome\""),
        "font_role should start as Chrome:\n{}",
        driver.screen()
    );

    let (gx, gy) = driver.find("Demo").expect("Demo tab label should paint");
    driver.click(gx, gy);
    driver.type_char('f');

    let (dx, dy) = driver.find("Data").expect("Data tab label should paint");
    driver.click(dx, dy);
    assert!(
        driver.screen_contains("\"font_role\": \"Editor\""),
        "pressing 'f' should toggle font_role to Editor:\n{}",
        driver.screen()
    );
}

/// Pressing `k` on the `Text Display` demo's log-tail variant scrolls up
/// and disables auto-scroll — visible in the status line.
#[test]
fn text_display_k_key_disables_auto_scroll() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_content_demo(&mut driver, "Text Display");
    assert!(driver.screen_contains("auto_scroll: true"));

    driver.type_char('k');

    assert!(
        driver.screen_contains("auto_scroll: false"),
        "pressing 'k' should disable auto_scroll:\n{}",
        driver.screen()
    );
}

/// The `Text Display` demo's word-wrap variant actually wraps its
/// over-wide line onto continuation rows instead of silently truncating
/// it. `TAILMARKER` is the very last word of that line (see
/// `demos::text_display`'s own `TAIL_MARKER` doc), so scrolling it into
/// view proves a continuation row exists and is painted — the property
/// the demo's in-module unit test can't observe since it only inspects
/// the `TextDisplayLine`s handed to the backend, never a painted screen.
#[test]
fn text_display_wrap_variant_scrolls_the_tail_marker_into_view() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_content_demo(&mut driver, "Text Display");

    let (vx, vy) = driver
        .find("Word-wrap (long line)")
        .expect("variant picker should list \"Word-wrap (long line)\"");
    driver.click(vx, vy);

    // Scroll down a bounded number of times until the wrapped tail word
    // comes into view, rather than assuming a fixed scroll distance tied
    // to this driver's exact terminal height.
    let mut found = driver.screen_contains("TAILMARKER");
    for _ in 0..20 {
        if found {
            break;
        }
        driver.type_char('j');
        found = driver.screen_contains("TAILMARKER");
    }
    assert!(
        found,
        "the word-wrap variant's long line should eventually scroll TAILMARKER into view:\n{}",
        driver.screen()
    );
}

/// Pressing `$` on the `Editor` demo's default ("Horizontal scroll")
/// variant jumps the cursor to the end of the 500-char line and scrolls
/// it into view.
#[test]
fn editor_hscroll_end_key_jumps_the_cursor() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_content_demo(&mut driver, "Editor");
    assert!(driver.screen_contains("col 1 / 500"));

    driver.type_char('$');

    assert!(
        driver.screen_contains("col 500 / 500"),
        "'$' should jump the cursor to the last column:\n{}",
        driver.screen()
    );
}

/// Switching the `Editor` demo to its "Font override" variant calls
/// `Backend::set_editor_font` exactly once.
#[test]
fn editor_font_variant_calls_set_editor_font_once() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_content_demo(&mut driver, "Editor");

    let (x, y) = driver
        .find("Font override")
        .expect("variant picker should list \"Font override\"");
    driver.click(x, y);

    assert!(
        driver.screen_contains("calls: 1"),
        "selecting the Font override variant should call set_editor_font once:\n{}",
        driver.screen()
    );
}

/// Typing a message and pressing Enter on the `Chat` demo's interactive
/// variant submits it; ticking the simulated "thinking" countdown
/// delivers the echoed assistant reply.
#[test]
fn chat_interactive_submit_delivers_the_simulated_reply() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 40);
    select_content_demo(&mut driver, "Chat");

    for c in "hello".chars() {
        driver.type_char(c);
    }
    driver.press_named(quadraui::NamedKey::Enter);

    // `ChatDemo::tick` counts down 5 ticks before delivering the reply.
    for _ in 0..6 {
        driver.tick();
    }

    assert!(
        driver.screen_contains("Echo: hello"),
        "submitting \"hello\" should deliver a simulated \"Echo: hello\" reply:\n{}",
        driver.screen()
    );
}

/// Switching the `Chat` demo to its "Markdown transcript" variant, then
/// typing and submitting (Ctrl+S), pushes the next canned exchange —
/// reaching `Chat::push_turn_markdown`.
#[test]
fn chat_transcript_ctrl_s_sends_the_next_canned_exchange() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 40);
    select_content_demo(&mut driver, "Chat");

    let (vx, vy) = driver
        .find("Markdown transcript")
        .expect("variant picker should list \"Markdown transcript\"");
    driver.click(vx, vy);
    assert!(driver.screen_contains("Connected."));

    driver.type_char('?');
    driver.ctrl_char('s');

    assert!(
        driver.screen_contains("How do I convert markdown to styled text?"),
        "Ctrl+S should send the first canned prompt and its markdown reply:\n{}",
        driver.screen()
    );
}

/// `Terminal` spawns a real PTY — only registered (and only compiled)
/// under the `terminal` feature, so this test only runs when that
/// feature is enabled (see `Cargo.toml`'s `terminal` entry).
#[cfg(feature = "terminal")]
#[test]
fn terminal_scripted_variant_shows_its_canned_output_after_ticking() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_content_demo(&mut driver, "Terminal");

    let (vx, vy) = driver
        .find("Scripted output")
        .expect("variant picker should list \"Scripted output\"");
    driver.click(vx, vy);

    // No real timer in the driver (see `TuiDriver::tick`'s doc) — poll a
    // bounded number of frames, pausing briefly between them so the real
    // child shell has a chance to actually run `printf` and the PTY
    // reader thread has a chance to deliver its output. The 30 s deadline
    // covers PowerShell's start-up on a loaded Windows CI runner; it only
    // costs time when the output never arrives.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut found = false;
    while std::time::Instant::now() < deadline {
        driver.tick();
        if driver.screen_contains("GALLERYSCRIPTOK") {
            found = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(
        found,
        "the scripted variant's canned command output should appear after polling:\n{}",
        driver.screen()
    );
}

// ── Data views demos — targeted interaction tests ──────────────────────────

/// Index of `"Data"` in [`GROUPS`] — where every Data views demo lives.
fn data_group_index() -> usize {
    GROUPS
        .iter()
        .position(|g| *g == "Data")
        .expect("GROUPS must include \"Data\"")
}

/// Navigate to the Data group and select the demo named `name` from the
/// sidebar.
fn select_data_demo<A: AppLogic>(driver: &mut TuiDriver<A>, name: &str) {
    click_group_zone(driver, data_group_index());
    let (x, y) = driver
        .find(name)
        .unwrap_or_else(|| panic!("{name} sidebar row should paint:\n{}", driver.screen()));
    driver.click(x, y);
}

/// Clicking the "Status" column header on the `Data Table` demo's
/// sortable variant sorts by it.
#[test]
fn data_table_header_click_sorts_by_that_column() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_data_demo(&mut driver, "Data Table");
    assert!(driver.screen_contains("sort: Name asc"));

    // Click near the right edge of the header text, not `find()`'s
    // default (the glyph's left edge): the column's divider sits
    // immediately to the left of "Status", and a click within 3 cells
    // of it resolves to `HeaderDivider`, not `Header` — the same
    // "anchor on the whole span, click away from the ambiguous edge"
    // rule `clicking_a_demo_widget_appends_to_the_event_log` uses above.
    let bounds = driver
        .find_bounds("Status")
        .unwrap_or_else(|| panic!("Status column header should paint:\n{}", driver.screen()));
    driver.click(
        bounds.x + bounds.width - 0.5,
        bounds.y + bounds.height / 2.0,
    );

    assert!(
        driver.screen_contains("sort: Status asc"),
        "clicking the Status header should sort by it:\n{}",
        driver.screen()
    );
}

/// Clicking the chevron of the collapsed "tests/" row on the `Tree`
/// demo's "File tree" variant expands it, revealing its hidden child; a
/// click on the title itself only selects the row.
#[test]
fn tree_file_variant_header_click_expands_it() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_data_demo(&mut driver, "Tree");

    let (vx, vy) = driver
        .find("File tree")
        .expect("variant picker should list \"File tree (expand/collapse)\"");
    driver.click(vx, vy);
    assert!(!driver.screen_contains("smoke.rs"));

    let (x, y) = driver
        .find("tests/")
        .unwrap_or_else(|| panic!("tests/ row should paint:\n{}", driver.screen()));
    driver.click(x, y);
    assert!(!driver.screen_contains("smoke.rs"));
    driver.click(x - 2.0, y);

    assert!(
        driver.screen_contains("smoke.rs"),
        "clicking the collapsed tests/ chevron should expand it:\n{}",
        driver.screen()
    );
}

/// Clicking a card on the `Board` demo's sprint-board variant selects
/// it, updating the status line.
#[test]
fn board_card_click_selects_it() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_data_demo(&mut driver, "Board");

    // The card box ellipsis-truncates its title at this terminal width
    // ("bug Fix memory leak i…", the label prefix plus as much of the
    // title as the card's inner width allows) — search for the prefix
    // that's guaranteed to paint, not the full title.
    let (x, y) = driver
        .find("Fix memory leak i")
        .unwrap_or_else(|| panic!("backlog card should paint:\n{}", driver.screen()));
    driver.click(x, y);

    assert!(
        driver.screen_contains("Selected: Fix memory leak in parser"),
        "clicking a card should select it and update the status line:\n{}",
        driver.screen()
    );
}

/// Pressing Enter on the `Pipeline` demo's default-focused stage fires
/// its action.
#[test]
fn pipeline_enter_fires_the_focused_stage_action() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_data_demo(&mut driver, "Pipeline");

    driver.press_named(quadraui::NamedKey::Enter);

    assert!(
        driver.screen_contains("Retry on 'Test'"),
        "Enter should fire the focused (Test) stage's Retry action:\n{}",
        driver.screen()
    );
}

/// Clicking a diff row on the `Diff View` demo reports which row (and
/// pane) was hit.
#[test]
fn diff_view_row_click_reports_the_hit_row() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_data_demo(&mut driver, "Diff View");

    let (x, y) = driver
        .find("original")
        .unwrap_or_else(|| panic!("left pane label should paint:\n{}", driver.screen()));
    driver.click(x, y);

    assert!(
        driver.screen_contains("clicked"),
        "clicking inside the diff view should report the hit in the status line:\n{}",
        driver.screen()
    );
}

/// Pressing Down on the `Minimap` demo scrolls the viewport, visible in
/// the status line's line counter.
#[test]
fn minimap_down_key_advances_the_line_counter() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_data_demo(&mut driver, "Minimap");
    assert!(driver.screen_contains("line 0"));

    driver.press_named(quadraui::NamedKey::Down);

    assert!(
        driver.screen_contains("line 1"),
        "Down should advance the minimap's scroll line counter:\n{}",
        driver.screen()
    );
}

/// Pressing space on the `Indicators` demo's Progress variant advances
/// the progress bar's percentage label.
#[test]
fn indicators_space_key_advances_progress() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_data_demo(&mut driver, "Indicators");
    assert!(driver.screen_contains("30%"));

    driver.type_char(' ');

    assert!(
        driver.screen_contains("40%"),
        "space should advance the progress bar by 10%:\n{}",
        driver.screen()
    );
}

/// Pressing `+` on the `Canvas` demo's first gauge raises its value,
/// visible in both the gauge label and the status line.
#[test]
fn canvas_plus_key_raises_the_gauge_value() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_data_demo(&mut driver, "Canvas");
    assert!(driver.screen_contains("gauge: 30%"));

    driver.type_char('+');

    assert!(
        driver.screen_contains("gauge: 40%"),
        "+ should raise the gauge value by 10:\n{}",
        driver.screen()
    );
}

/// Clicking the `Image` demo's "File" menu item activates it — a more
/// reliable click target than the logo itself: TUI paints the logo's
/// `fallback_text` centered in the full icon slot, while
/// `Image::layout`'s `Contain`-fit hit box is a much smaller,
/// independently-centered sub-rect (real on GTK, where the fallback
/// text and the rasterised pixels occupy the same bounds) — the
/// per-crate `tui_tests` module below pins the logo click at an exact,
/// hand-computed coordinate instead of relying on `find()`'s glyph
/// center to land inside that smaller box.
#[test]
fn image_menu_item_click_reports_in_the_status_line() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_data_demo(&mut driver, "Image");

    let (x, y) = driver
        .find("File")
        .unwrap_or_else(|| panic!("File menu item should paint:\n{}", driver.screen()));
    driver.click(x, y);

    assert!(
        driver.screen_contains("activated: &File"),
        "clicking the File menu item should update the status line:\n{}",
        driver.screen()
    );
}

/// Clicking the expanded "src/main.rs" header on the `Search Panel`
/// demo collapses it, hiding its match rows.
#[test]
fn search_panel_header_click_collapses_the_file_group() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_data_demo(&mut driver, "Search Panel");
    assert!(driver.screen_contains("fn main()"));

    let (x, y) = driver
        .find("src/main.rs")
        .unwrap_or_else(|| panic!("src/main.rs header should paint:\n{}", driver.screen()));
    driver.click(x, y);

    assert!(
        driver.screen_contains("Collapsed src/main.rs"),
        "clicking the header should collapse it and update the status line:\n{}",
        driver.screen()
    );
}

/// Clicking a row on the `Message List` demo reports its index and
/// text in the status line.
#[test]
fn message_list_row_click_reports_the_row_text() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_data_demo(&mut driver, "Message List");

    let (x, y) = driver
        .find("row 0:")
        .unwrap_or_else(|| panic!("first row should paint:\n{}", driver.screen()));
    driver.click(x, y);

    assert!(
        driver.screen_contains("clicked row 0"),
        "clicking the first row should report it in the status line:\n{}",
        driver.screen()
    );
}

// ── Overlays, feedback & platform demos — targeted interaction tests ──────

/// A plain `Char` key with no modifiers — shorthand for the scripted
/// `queue_dialog_events` input the native-dialog demos below drive the
/// nested TUI dialog loop with.
fn char_key(c: char) -> quadraui::UiEvent {
    quadraui::UiEvent::KeyPressed {
        key: quadraui::Key::Char(c),
        modifiers: quadraui::Modifiers::default(),
        repeat: false,
    }
}

fn named_key(key: quadraui::NamedKey) -> quadraui::UiEvent {
    quadraui::UiEvent::KeyPressed {
        key: quadraui::Key::Named(key),
        modifiers: quadraui::Modifiers::default(),
        repeat: false,
    }
}

/// `Tab` gives the `Toast` demo's stack keyboard focus (seeded on the
/// newest toast's dismiss button); `Enter` then dismisses it.
#[test]
fn toast_tab_focus_then_enter_dismisses_the_focused_toast() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_overlays_demo(&mut driver, 0);

    driver.type_char('1');
    assert!(
        driver.screen_contains("Toast #1"),
        "pressing 1 should add an Info toast:\n{}",
        driver.screen()
    );

    driver.press_named(quadraui::NamedKey::Tab);
    driver.press_named(quadraui::NamedKey::Enter);
    assert!(
        !driver.screen_contains("Toast #1"),
        "Tab to focus the stack then Enter should dismiss the focused toast:\n{}",
        driver.screen()
    );
}

/// Switching the `Tooltip` demo to its `Full` variant shows a title by
/// default; `t` toggles it off.
#[test]
fn tooltip_full_variant_title_toggle_flips_the_status_line() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_overlays_demo(&mut driver, 1);
    assert!(driver.screen_contains("border: Sides"));

    let (x, y) = driver
        .find("Full")
        .unwrap_or_else(|| panic!("\"Full\" variant should paint:\n{}", driver.screen()));
    driver.click(x, y);
    assert!(
        driver.screen_contains("title: true"),
        "Full variant should start with the title shown:\n{}",
        driver.screen()
    );

    driver.type_char('t');
    assert!(
        driver.screen_contains("title: false"),
        "t should toggle the title off:\n{}",
        driver.screen()
    );
}

/// The `Dialog` demo's whole point — the click-through-a-modal bug
/// class: a click that lands inside the open dialog must never fall
/// through to the row list underneath it, and a click on one of the
/// dialog's own buttons must close it.
#[test]
fn dialog_click_inside_modal_does_not_select_the_row_behind_it() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_overlays_demo(&mut driver, 2);
    assert!(driver.screen_contains("selected: nothing"));

    let (ox, oy) = driver
        .find("Open dialog")
        .unwrap_or_else(|| panic!("\"Open dialog\" row should paint:\n{}", driver.screen()));
    driver.click(ox, oy);
    assert!(
        driver.screen_contains("Confirm delete"),
        "clicking Open dialog should open the modal:\n{}",
        driver.screen()
    );

    let (bx, by) = driver
        .find("Really delete?")
        .unwrap_or_else(|| panic!("dialog body should paint:\n{}", driver.screen()));
    driver.click(bx, by);
    assert!(
        driver.screen_contains("selected: nothing") && driver.screen_contains("Confirm delete"),
        "a click inside the dialog on no button must neither select the row \
         behind it nor close the dialog:\n{}",
        driver.screen()
    );

    let (okx, oky) = driver
        .find("OK")
        .unwrap_or_else(|| panic!("OK button should paint:\n{}", driver.screen()));
    driver.click(okx, oky);
    assert!(
        !driver.screen_contains("Confirm delete"),
        "clicking OK should close the dialog:\n{}",
        driver.screen()
    );
}

/// `Message Dialog`'s "Direct controller" variant: Enter opens the
/// confirm dialog, Enter again activates its default button.
#[test]
fn message_dialog_direct_controller_enter_opens_then_resolves() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_overlays_demo(&mut driver, 3);
    assert!(driver.screen_contains("Direct controller"));

    driver.press_named(quadraui::NamedKey::Enter);
    assert!(
        driver.screen_contains("Unsaved Changes"),
        "Enter should open the confirm dialog:\n{}",
        driver.screen()
    );

    driver.press_named(quadraui::NamedKey::Enter);
    assert!(
        driver.screen_contains("Resolved: gallery:message-dialog:save"),
        "a second Enter should activate the default (Save) button:\n{}",
        driver.screen()
    );
}

/// `Message Dialog`'s "Native service" variant: scripting `Right` then
/// `Enter` on the nested TUI dialog loop resolves the non-default
/// button, proving `backend.services().show_message_dialog` returns a
/// real choice on TUI, not just an in-canvas paint.
#[test]
fn message_dialog_native_service_resolves_a_real_non_default_button_on_tui() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_overlays_demo(&mut driver, 3);

    let (x, y) = driver.find("Native service").unwrap_or_else(|| {
        panic!(
            "\"Native service\" variant should paint:\n{}",
            driver.screen()
        )
    });
    driver.click(x, y);

    driver.queue_dialog_events(vec![
        named_key(quadraui::NamedKey::Right),
        named_key(quadraui::NamedKey::Enter),
    ]);
    driver.press_named(quadraui::NamedKey::Enter);
    assert!(
        driver.screen_contains("Discarded"),
        "Right then Enter on the nested loop should resolve the non-default (Discard) button:\n{}",
        driver.screen()
    );
}

/// The `Help Overlay` demo is context-sensitive: `?` on the "Source
/// Control" variant shows that panel's own registered action, and the
/// "Settings (no help)" variant still opens a visible fallback instead
/// of silently swallowing the key.
#[test]
fn help_overlay_is_context_sensitive_per_variant() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_overlays_demo(&mut driver, 4);

    let (x, y) = driver.find("Source Control").unwrap_or_else(|| {
        panic!(
            "\"Source Control\" variant should paint:\n{}",
            driver.screen()
        )
    });
    driver.click(x, y);
    driver.type_char('?');
    assert!(
        driver.screen_contains("Commit"),
        "? on Source Control should show that panel's own registered action:\n{}",
        driver.screen()
    );
    driver.type_char('?');

    let (sx, sy) = driver.find("Settings (no help)").unwrap_or_else(|| {
        panic!(
            "\"Settings (no help)\" variant should paint:\n{}",
            driver.screen()
        )
    });
    driver.click(sx, sy);
    driver.type_char('?');
    assert!(
        driver.screen_contains("No help available"),
        "? on the Settings variant must still open a visible fallback:\n{}",
        driver.screen()
    );
}

/// `Context Menu`: right-click opens the painted menu (TUI has no
/// native menu, so every `MenuStyle` resolves to `Custom`), clicking an
/// item reports it in the status line, and picking the `Native` variant
/// changes the requested style while the effective one stays `custom`.
#[test]
fn context_menu_right_click_then_item_click_activates_it() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_overlays_demo(&mut driver, 5);

    let main = driver
        .inventory()
        .zones()
        .iter()
        .find(|z| z.id == quadraui::WidgetId::new("app-shell:main-content"))
        .expect("app-shell:main-content zone should be registered")
        .bounds;
    let lh = driver.backend().line_height();
    driver.right_click(main.x + main.width / 2.0, main.y + 4.0 * lh);
    assert!(
        driver.screen_contains("Copy"),
        "right-click should open the painted context menu:\n{}",
        driver.screen()
    );

    // "Cut"/"Copy" each carry a leading icon, so the menu reserves a
    // 2-cell gutter for every row: the icon's fallback glyph (`X`/`C`)
    // sits one blank cell left of the label, never running straight
    // into it.
    let screen = driver.screen();
    assert!(
        screen.contains("X Cut") && screen.contains("C Copy"),
        "icon glyphs must sit one blank cell left of their labels:\n{screen}"
    );
    assert!(
        !screen.contains("XCut") && !screen.contains("CCopy"),
        "icon glyphs must not run directly into their labels with no gap:\n{screen}"
    );

    let (cx, cy) = driver
        .find("Copy")
        .unwrap_or_else(|| panic!("Copy item should paint:\n{}", driver.screen()));
    driver.click(cx, cy);
    assert!(
        driver.screen_contains("Last action: gallery:ctx:copy"),
        "clicking Copy should report its id in the status line:\n{}",
        driver.screen()
    );

    let (nx, ny) = driver
        .find("Native")
        .unwrap_or_else(|| panic!("\"Native\" variant should paint:\n{}", driver.screen()));
    driver.click(nx, ny);
    assert!(
        driver.screen_contains("style=Native") && driver.screen_contains("effective=custom"),
        "picking the Native variant should request it; TUI always resolves to custom:\n{}",
        driver.screen()
    );
}

/// `Clipboard`: Ctrl-C copies the seeded text (status confirms the
/// write completed), proving the call reaches
/// `PlatformServices::clipboard()` without panicking/blocking.
#[test]
fn clipboard_ctrl_c_confirms_the_copy() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_overlays_demo(&mut driver, 6);
    assert!(driver.screen_contains("Copy me to the system clipboard!"));

    driver.ctrl_char('c');
    assert!(
        driver.screen_contains("Copied"),
        "Ctrl-C should update the status to confirm the copy:\n{}",
        driver.screen()
    );
}

/// `File Dialog`'s open/save legs resolve a real path through the
/// nested TUI dialog loop; the folder leg has no in-canvas fallback
/// wired up yet and so deliberately returns `None` unconditionally on
/// TUI.
#[test]
fn file_dialog_open_confirms_a_real_path_on_tui() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_overlays_demo(&mut driver, 7);

    driver.queue_dialog_events(vec![
        char_key('m'),
        char_key('a'),
        char_key('i'),
        char_key('n'),
        named_key(quadraui::NamedKey::Enter),
    ]);
    driver.type_char('o');
    assert!(
        driver.screen_contains("Opened:") && driver.screen_contains("main.rs"),
        "typing a filter that narrows to main.rs then Enter must confirm that real path:\n{}",
        driver.screen()
    );
}

#[test]
fn file_dialog_save_confirms_the_seeded_filename_on_tui() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_overlays_demo(&mut driver, 7);

    driver.queue_dialog_events(vec![named_key(quadraui::NamedKey::Enter)]);
    driver.type_char('s');
    assert!(
        driver.screen_contains("Save as:") && driver.screen_contains("untitled.txt"),
        "immediate Enter must save under the seeded filename:\n{}",
        driver.screen()
    );
}

#[test]
fn file_dialog_folder_reports_unsupported_on_tui() {
    let mut driver = driver_with_shell(GalleryApp::new(), GalleryApp::config(), 100, 32);
    select_overlays_demo(&mut driver, 7);

    driver.type_char('f');
    assert!(
        driver.screen_contains("unsupported"),
        "the folder dialog must report None as unsupported on TUI:\n{}",
        driver.screen()
    );
}
