//! Headless, permission-free screenshot of the db_client showcase on the
//! macOS backend (Core Graphics into an off-screen bitmap — no window, no
//! Screen Recording permission needed), for visual-polish iteration.
//! `#[ignore]`d since it writes a file rather than asserting; run with
//! `cargo test --features macos,tui,tui-images --test macos_db_client_capture -- --ignored --nocapture`
//! (`tui-images` pulls in the `image` crate this file's own PNG writer
//! needs — `macos`/`tui` alone compile the driver but not `write_mac_png`).
// `target_os = "macos"` alone isn't enough to gate this file out of a
// build that doesn't enable `macos`/`tui-images` (e.g. CI's
// `cargo check -p quadraui --features gtk --all-targets` macOS-runner
// leg, or a plain `--features tui` build on a Mac): both are true on
// this target regardless of which crate features are on, and this file
// needs `quadraui::macos::{testing, headless}` (the `macos` feature)
// and the `image` crate (the `tui-images` feature, pulled in for
// `write_mac_png`) to compile at all.
#![cfg(all(target_os = "macos", feature = "macos", feature = "tui-images"))]

#[allow(dead_code)]
#[path = "../examples/common/mod.rs"]
mod common;

use quadraui::macos::testing::driver_with_shell;
use quadraui::NamedKey;

/// Mirrors `quadraui-gallery/src/capture.rs`'s `write_mac_png` +
/// `composite_over_white` — `BitmapSurface` is transparent-black where
/// nothing painted and premultiplied-alpha where it did, so a straight
/// PNG dump of the raw bytes reads dark/transparent at every margin;
/// this flattens it onto opaque white the way the real window background
/// would read.
fn write_mac_png(
    surface: &quadraui::macos::headless::BitmapSurface,
    width: u32,
    height: u32,
    path: &std::path::Path,
) {
    let mut flattened = Vec::with_capacity(surface.bytes().len());
    for px in surface.bytes().chunks_exact(4) {
        let (r, g, b, a) = (px[0], px[1], px[2], px[3]);
        let inv = 255 - a;
        flattened.push(r.saturating_add(inv));
        flattened.push(g.saturating_add(inv));
        flattened.push(b.saturating_add(inv));
        flattened.push(255);
    }
    let img = image::RgbaImage::from_raw(width, height, flattened)
        .expect("BitmapSurface byte length must be exactly width * height * 4");
    img.save(path).expect("write png");
}

/// `DB_CLIENT_CAPTURE_WIDTH`/`_HEIGHT` default to 1200x760 — the size every
/// prior round was eyeballed at exclusively, which is exactly how a
/// reduced-width overflow bug (the toolbar/tab-strip never getting
/// narrower than that) went unnoticed. Override both to actually test a
/// cramped window instead of just asserting it from memory.
///
/// `DB_CLIENT_CAPTURE_OPEN_DIALOG=1` opens the New Connection dialog
/// first — the same Ctrl+N the app's own toolbar button and shortcut
/// use (`DbClientApp::handle`'s `UiEvent::KeyPressed` arm, `Key::Char('n')`
/// with the control modifier) — before capturing, so the modal backdrop
/// fix is visible in the PNG rather than only proven by the TUI driver
/// test.
///
/// `DB_CLIENT_CAPTURE_RESIZE_DIVIDER=1` instead drags the results
/// table's `name`/`email` header divider right by 40px before
/// capturing, the same gesture
/// `dragging_a_results_table_divider_resizes_only_that_column`
/// (`tui_example_driver.rs`) exercises headlessly, so the fixed resize
/// behaviour shows up in a real rendered frame too.
///
/// `DB_CLIENT_CAPTURE_OPEN_SCHEMA_DIFF=1` opens the Ctrl+K palette and
/// clicks "Compare schema..." — the same click-to-focus-then-Enter
/// round trip `db_client_app_palette_compare_schema_targets_the_active_table`
/// (`tui_example_driver.rs`) drives headlessly — so the new schema-diff
/// tab shows up in a real rendered frame.
///
/// `DB_CLIENT_CAPTURE_OPEN_ER_DIAGRAM=1` does the same for "Open ER
/// diagram", matching `db_client_app_palette_opens_er_diagram_tab_with_table_boxes`.
///
/// `DB_CLIENT_CAPTURE_OPEN_AI_PANEL=1` clicks the AI panel's
/// activity-bar icon, types a message that triggers the "slow query"
/// canned reply, submits it, and ticks the simulated "thinking" delay
/// down to deliver it — the same round trip
/// `db_client_app_ai_panel_chip_insert_and_toast`
/// (`tui_example_driver.rs`) drives headlessly — so the panel's
/// transcript, rendered markdown and suggested-query chip buttons show
/// up in a real rendered frame.
///
/// `DB_CLIENT_CAPTURE_GRID_VIEW=1` clicks the Explorer panel's "Grid"
/// view-toggle button — the same click
/// `db_client_app_sidebar_connections_grid_toggle` (`tui_example_driver.rs`)
/// drives headlessly — so the connections card-grid's full
/// name/type/stat label shows up in a real rendered frame on a backend
/// where `IconGrid`'s two-line wrap actually applies (see that test's
/// own doc on why the TUI assertions can't reach this far).
///
/// `DB_CLIENT_CAPTURE_OPEN_MULTIQUERY=1` opens the Ctrl+K palette and
/// clicks "New Query (multi-statement)" — the same round trip
/// `db_client_app_multiquery_tab_shows_three_resizable_result_sets`
/// drives headlessly — so the SQL header strip and the three
/// `SplitTree`-resizable result-set panes show up in a real rendered
/// frame.
///
/// `DB_CLIENT_CAPTURE_OPEN_PERFORMANCE=1` does the same for "Open
/// Performance tab", then clicks "Run benchmark" and ticks the
/// simulated run delay partway down — matching
/// `db_client_app_performance_tab_run_benchmark_appends_a_bar`'s own
/// round trip — so the bar chart, the run button's "Running..." label
/// and the `Spinner` all show up in a real rendered frame.
///
/// `DB_CLIENT_CAPTURE_OPEN_EXPORT_WIZARD=1` opens the Ctrl+K palette's
/// "Export results..." and clicks Next, landing on step 2 (Destination)
/// — the real `Browse...` button and the two options checkboxes — so the
/// export wizard shows up in a real rendered frame; the full three-step
/// round trip (including the real `FolderPicker` and the completion
/// toast) is already proven headlessly by
/// `db_client_app_export_wizard_full_round_trip`.
///
/// `DB_CLIENT_CAPTURE_OPEN_SETTINGS=1` clicks the gear icon pinned to the
/// bottom of the activity bar, then changes the row-limit `Select`, the
/// auto-complete `Switch` and the Word wrap checkbox — the same controls
/// `db_client_app_settings_dialog_round_trip` (`tui_example_driver.rs`)
/// drives headlessly — so every real control the Electron reference's
/// own settings form has shows up mid-edit in a real rendered frame.
///
/// `DB_CLIENT_CAPTURE_SHOW_MENU_BAR=1` opens the File dropdown — the
/// macOS counterpart of `db_client_app_menu_bar_commands`
/// (`tui_example_driver.rs`). Real macOS declares `BackendCaps::native_menu`,
/// so a live run installs the File/Edit/View/Query/Help bar as the real
/// system menu bar instead of painting it; `quadraui::macos::testing`'s
/// headless driver forces `MenuStyle::Custom` for exactly this reason
/// (a `BitmapSurface` has no system menu bar to attach a real `NSMenu`
/// to), so this capture shows the *same* painted degrade
/// `db_client_app_menu_bar_commands` already proves headlessly on TUI —
/// genuinely rendered here through the macOS rasteriser, not a stand-in.
///
/// `DB_CLIENT_CAPTURE_OPEN_TERMINAL=1` clicks the bottom panel's
/// TERMINAL tab, clicks inside it to focus the real `Terminal` widget,
/// types `\dt` and presses Enter — matching
/// `db_client_app_terminal_tab_echoes_command`'s own round trip — so the
/// scripted `psql` session and its canned relation listing show up in a
/// real rendered frame.
#[test]
#[ignore]
fn capture_db_client_png() {
    let app = common::db_client_app::DbClientApp::new();
    let config = app.config();
    let w = std::env::var("DB_CLIENT_CAPTURE_WIDTH")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1200u32);
    let h = std::env::var("DB_CLIENT_CAPTURE_HEIGHT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(760u32);
    let mut driver = driver_with_shell(app, config, w, h);
    driver.render();

    if std::env::var("DB_CLIENT_CAPTURE_OPEN_DIALOG").as_deref() == Ok("1") {
        driver.ctrl_char('n');
        driver.render();
    }

    if std::env::var("DB_CLIENT_CAPTURE_RESIZE_DIVIDER").as_deref() == Ok("1") {
        // `find("EMAIL").0` is this span's horizontal *center*
        // (`DriverCore::find`, shared by `MacDriver`/`WinDriver`), not its
        // left edge — unlike `TuiDriver::find`, which returns
        // `b.x + 0.5` (the span's left edge, cell-snapped). The divider
        // between `NAME` and `EMAIL` sits at `EMAIL`'s own left edge, one
        // point before its padded label text starts, so this must read
        // `find_bounds` directly rather than reusing the TUI test's
        // `find(...).0 - 1.0` recipe, which on this backend lands deep
        // inside the `EMAIL` header's own label instead of on the
        // divider. Column headers paint uppercase (matching the Electron
        // reference's own header styling), so the search text must too.
        let email_x = driver
            .find_bounds("EMAIL")
            .expect("EMAIL header should paint")
            .x;
        let (_, header_y) = driver.find("NAME").expect("NAME header should paint");
        let divider_x = email_x - 1.0;
        driver.drag(divider_x, header_y, divider_x + 40.0, header_y);
        driver.render();
    }

    if std::env::var("DB_CLIENT_CAPTURE_OPEN_SCHEMA_DIFF").as_deref() == Ok("1") {
        driver.ctrl_char('k');
        driver.render();
        let (x, y) = driver
            .find("Compare schema...")
            .expect("palette should list Compare schema...");
        driver.click(x, y);
        driver.render();
        driver.press_named(NamedKey::Enter);
        driver.render();
    }

    if std::env::var("DB_CLIENT_CAPTURE_OPEN_ER_DIAGRAM").as_deref() == Ok("1") {
        driver.ctrl_char('k');
        driver.render();
        let (x, y) = driver
            .find("Open ER diagram")
            .expect("palette should list Open ER diagram");
        driver.click(x, y);
        driver.render();
        driver.press_named(NamedKey::Enter);
        driver.render();
    }

    if std::env::var("DB_CLIENT_CAPTURE_OPEN_AI_PANEL").as_deref() == Ok("1") {
        let (ax, ay) = driver
            .find("A")
            .expect("the AI panel's activity-bar icon should paint");
        driver.click(ax, ay);
        driver.render();

        let (send_x, send_y) = driver
            .find("Send")
            .expect("the AI panel's composer Send segment should paint");
        driver.click((send_x - 40.0).max(0.0), send_y);
        driver.render();
        for c in "tell me about a slow query".chars() {
            driver.type_char(c);
        }
        driver.press_named(NamedKey::Enter);
        driver.render();
        for _ in 0..7 {
            driver.tick();
        }
        driver.render();

        // Click the first suggested-query chip too, so the captured
        // frame also shows its full SQL landed in the active query
        // tab's editor and the "Inserted into query tab" toast.
        let (cx, cy) = driver
            .find("CREATE INDEX")
            .expect("the first suggested-query chip button should paint");
        driver.click(cx, cy);
        driver.render();
    }

    if std::env::var("DB_CLIENT_CAPTURE_GRID_VIEW").as_deref() == Ok("1") {
        // Icon-only now (quadraui#3430) -- "G" is `"table"`'s own ASCII
        // fallback, the same single-letter-icon convention the AI
        // panel's "A" search above already relies on.
        let (x, y) = driver
            .find("G")
            .expect("the Grid view-toggle button should paint");
        driver.click(x, y);
        driver.render();
    }

    if std::env::var("DB_CLIENT_CAPTURE_OPEN_MULTIQUERY").as_deref() == Ok("1") {
        driver.ctrl_char('k');
        driver.render();
        let (x, y) = driver
            .find("New Query (multi-statement)")
            .expect("palette should list New Query (multi-statement)");
        driver.click(x, y);
        driver.render();
        driver.press_named(NamedKey::Enter);
        driver.render();
    }

    if std::env::var("DB_CLIENT_CAPTURE_OPEN_PERFORMANCE").as_deref() == Ok("1") {
        driver.ctrl_char('k');
        driver.render();
        let (x, y) = driver
            .find("Open Performance tab")
            .expect("palette should list Open Performance tab");
        driver.click(x, y);
        driver.render();
        driver.press_named(NamedKey::Enter);
        driver.render();

        let (bx, by) = driver
            .find("Run benchmark")
            .expect("the Run benchmark button should paint");
        driver.click(bx, by);
        driver.render();
        // Partway through the simulated run, not all the way — the
        // `Spinner` and the button's "Running..." label are the point
        // of this capture, not the completed bar
        // (`db_client_app_performance_tab_run_benchmark_appends_a_bar`
        // already proves completion headlessly).
        for _ in 0..3 {
            driver.tick();
        }
        driver.render();
    }

    if std::env::var("DB_CLIENT_CAPTURE_OPEN_EXPORT_WIZARD").as_deref() == Ok("1") {
        driver.ctrl_char('k');
        driver.render();
        let (x, y) = driver
            .find("Export results...")
            .expect("palette should list Export results...");
        driver.click(x, y);
        driver.render();
        driver.press_named(NamedKey::Enter);
        driver.render();

        // Advance to step 2 (Destination): the real Browse... button and
        // the two options checkboxes — more visually interesting than
        // step 1's single Select, and `db_client_app_export_wizard_full_round_trip`
        // already proves the full three-step round trip headlessly.
        let (nx, ny) = driver.find("Next").expect("the Next button should paint");
        driver.click(nx, ny);
        driver.render();
    }

    if std::env::var("DB_CLIENT_CAPTURE_OPEN_SETTINGS").as_deref() == Ok("1") {
        // The gear's fallback glyph is `"S"` (`PanelDefinition::icon`),
        // but macOS has real Nerd Font glyphs available, so
        // `with_panel_icon`'s `Icon::codicon("settings-gear", "S")`
        // paints the glyph, not the ASCII fallback — searching for the
        // literal `settings-gear` codepoint (`src/codicon_names.rs`)
        // finds the real painted icon instead of a stray "S" elsewhere
        // on screen (e.g. inside "SELECT").
        let (x, y) = driver
            .find("\u{eb51}")
            .expect("the Settings gear codicon should paint");
        driver.click(x, y);
        driver.render();

        // `Select::popups`'s own doc: on a pixel backend a click only
        // opens the option list, it doesn't move the choice directly
        // (unlike TUI's cell-grid one-step cycle) — a second click, on
        // the now-open popup's own "250 rows" row, actually picks it.
        let (x, y) = driver
            .find("100 rows")
            .expect("the row-limit Select should paint");
        driver.click(x, y);
        driver.render();
        let (x, y) = driver
            .find("250 rows")
            .expect("the open option list should show 250 rows");
        driver.click(x, y);
        driver.render();

        let (x, y) = driver
            .find("Auto-complete")
            .expect("the Auto-complete label should paint");
        driver.click(x + 200.0, y);
        driver.render();

        let (x, y) = driver
            .find("Word wrap")
            .expect("the Word wrap label should paint");
        driver.click(x + 200.0, y);
        driver.render();
    }

    if std::env::var("DB_CLIENT_CAPTURE_SHOW_MENU_BAR").as_deref() == Ok("1") {
        let (x, y) = driver
            .find("File")
            .expect("the File menu label should paint");
        driver.click(x, y);
        driver.render();
    }

    if std::env::var("DB_CLIENT_CAPTURE_OPEN_TERMINAL").as_deref() == Ok("1") {
        let (tx, ty) = driver
            .find("TERMINAL")
            .expect("the bottom panel's TERMINAL tab should paint");
        driver.click(tx, ty);
        driver.render();

        // `Terminal`'s cell-grid content paints through a bespoke
        // rasteriser path that (unlike every other primitive this file
        // captures through) doesn't register painted glyphs as a
        // `find()`-able text run on the macOS backend — a real
        // `screenshot`-vs-`find()` gap, flagged rather than worked
        // around with a hand-measured click: `tx, ty + 20.0` lands just
        // below the tab strip (one strip-height's own `+20` margin,
        // the same found-position-plus-offset idiom the AI panel
        // capture above already uses for its Send segment) to give the
        // real `Terminal` widget routing focus with a real click,
        // proven headlessly by `db_client_app_terminal_tab_echoes_command`
        // (which *can* use `find`, on the TUI backend).
        driver.click(tx, ty + 20.0);
        driver.render();
        for c in "\\dt".chars() {
            driver.type_char(c);
        }
        driver.render();
        driver.press_named(NamedKey::Enter);
        driver.render();
    }

    let out = std::env::var("DB_CLIENT_CAPTURE_PATH")
        .unwrap_or_else(|_| "/tmp/db_client_capture.png".to_string());
    write_mac_png(driver.surface(), w, h, std::path::Path::new(&out));
    eprintln!("wrote {out} ({w}x{h})");
}
