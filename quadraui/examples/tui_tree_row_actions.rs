//! TUI runner for the `TreeRow::actions` per-row action button demo.
//!
//! A small file list, each row carrying a pin/unpin `RowAction` at its
//! right edge. `v` toggles between on-hover and always-shown action
//! visibility; q/Esc quits. See
//! `examples/common/tree_row_actions_demo.rs` for the full story.

#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::tui::run(common::tree_row_actions_demo::TreeRowActionsDemo::new())
}
