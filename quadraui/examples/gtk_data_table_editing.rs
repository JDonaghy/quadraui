//! GTK `DataTable` inline cell edit smoke test.
//!
//! ```sh
//! cargo run --example gtk_data_table_editing --features gtk
//! ```
//!
//! ↑/↓ or click to select a row, ←/→ to move the keyboard's column
//! cursor, F2 or a double-click on a cell to start editing it, Enter/Tab
//! to commit, Escape to cancel, q to quit.

#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::gtk::run(common::DataTableEditingApp::new())
}
