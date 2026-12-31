//! GTK runner for the split-button toolbar demo — the same
//! `ToolbarSplitDemo` `AppLogic` `tui_toolbar_split` runs.
//!
//! Run with: `cargo run --example gtk_toolbar_split --features gtk`

#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::gtk::run(common::ToolbarSplitDemo::new())
}
