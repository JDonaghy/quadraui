//! GTK runner for the stacked toolbar-button demo — the same
//! `ToolbarStackDemo` `AppLogic` `tui_toolbar_stack` runs.
//!
//! Run with: `cargo run --example gtk_toolbar_stack --features gtk`

#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::gtk::run(common::ToolbarStackDemo::new())
}
