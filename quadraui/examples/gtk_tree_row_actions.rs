//! GTK runner for the `RowActionTree` per-row action button demo.
//!
//! A small file list, each row carrying a pin/unpin `RowAction` at its
//! right edge. `v` toggles between on-hover and always-shown action
//! visibility; q/Esc quits. See
//! `examples/common/tree_row_actions_demo.rs` for the full story.
//!
//! ```sh
//! cargo run --example gtk_tree_row_actions --features gtk
//! ```

#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::gtk::run(common::tree_row_actions_demo::TreeRowActionsDemo::new())
}
