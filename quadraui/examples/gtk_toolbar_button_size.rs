//! GTK runner for the `ButtonSize::Large` toolbar demo — the same
//! `ToolbarButtonSizeDemo` `AppLogic` `tui_toolbar_button_size` runs.
//!
//! Run with: `cargo run --example gtk_toolbar_button_size --features gtk`

#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::gtk::run(common::ToolbarButtonSizeDemo::new())
}
