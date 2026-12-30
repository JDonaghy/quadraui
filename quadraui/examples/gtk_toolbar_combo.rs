//! GTK runner for the toolbar combo demo — the same `ToolbarComboDemo`
//! `AppLogic` `tui_toolbar_combo` runs.
//!
//! Run with: `cargo run --example gtk_toolbar_combo --features gtk`

#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::gtk::run(common::ToolbarComboDemo::new())
}
