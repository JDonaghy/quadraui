//! `TabBarReorderDemo` `AppLogic` + `quadraui::tui::run` example.
//!
//! Four tabs in one `TabBar`: press one, drag it past another, release —
//! `TabBarEvent::TabReordered` moves it in this demo's own tab list, and
//! the status line echoes the move and the new order. Click a tab (no
//! drag) activates it as usual; `q` quits.
//!
//! ```sh
//! cargo run --example tui_tab_bar_reorder --features tui
//! ```

#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::tui::run(common::TabBarReorderDemo::new())
}
