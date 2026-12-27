//! `TabBarOverflowDemo` `AppLogic` + `quadraui::tui::run` example.
//!
//! A dozen tabs, more than fit in a typical terminal width: the strip
//! reserves a column on each side that has hidden tabs and paints a
//! `‹`/`›` chevron into it. Left/Right moves the active tab and scrolls
//! the strip to keep it in view; `q` quits.
//!
//! ```sh
//! cargo run --example tui_tab_bar_overflow --features tui
//! ```

#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::tui::run(common::TabBarOverflowDemo::new())
}
