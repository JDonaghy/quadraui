//! Black-box coverage for `quadraui-lua`'s second consumer: the example
//! Rust host (`examples/host.rs`) running `examples/hello.lua` as a whole
//! TUI app, driven headlessly through [`TuiDriver`] -- the same
//! event -> handle -> render path `cargo run --example host` takes, just
//! against an in-memory `TestBackend`. The example source is pulled in
//! via the canonical `#[path]` include, so these tests exercise the
//! exact code a user runs.

use quadraui::tui::testing::TuiDriver;

#[path = "../examples/host.rs"]
#[allow(dead_code)]
mod host_ex;
use host_ex::HelloApp;

const HELLO_LUA: &str = include_str!("../examples/hello.lua");

fn driver() -> TuiDriver<HelloApp> {
    let app = HelloApp::new(HELLO_LUA).expect("hello.lua should load cleanly");
    TuiDriver::new(app, 80, 24)
}

/// Every widget `hello.lua` builds paints something recognisable on the
/// first frame: the menu bar, every file in the list, a data-table cell,
/// and the status bar's initial text.
#[test]
fn hello_renders_every_widget() {
    let driver = driver();
    assert!(driver.screen_contains("File"), "{}", driver.screen());
    assert!(driver.screen_contains("README.md"), "{}", driver.screen());
    assert!(driver.screen_contains("Cargo.toml"), "{}", driver.screen());
    assert!(driver.screen_contains("4.2 KB"), "{}", driver.screen());
    assert!(driver.screen_contains("Ready"), "{}", driver.screen());
}

/// Clicking a list row delivers `UiEvent::List` to `hello.lua`'s own
/// `SelectionChanged` handler, which calls the retained `status` widget's
/// `handle:set` -- a real round trip through the registry, the store and
/// the Lua callback, not just a Rust-side assertion on the descriptor.
#[test]
fn clicking_a_list_row_updates_the_status_bar_through_a_lua_callback() {
    let mut driver = driver();
    let (x, y) = driver
        .find("Cargo.toml")
        .expect("Cargo.toml should be on screen");
    driver.click(x, y);
    assert!(
        driver.screen_contains("Selected Cargo.toml (1.1 KB)"),
        "{}",
        driver.screen()
    );
}

/// Double-clicking a row calls the example-only `app.show_dialog` global
/// host.rs installs, which opens the host-owned [`MessageDialog`] overlay
/// -- the one widget `hello.lua` never builds through `ui.widget` itself.
#[test]
fn double_clicking_a_list_row_opens_the_hosts_own_dialog() {
    let mut driver = driver();
    let (x, y) = driver
        .find("README.md")
        .expect("README.md should be on screen");
    driver.double_click(x, y);
    assert!(
        driver.screen_contains("File Details"),
        "{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("README.md -- 4.2 KB"),
        "{}",
        driver.screen()
    );
}
