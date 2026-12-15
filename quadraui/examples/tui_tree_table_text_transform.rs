//! TUI runner for the `TreeTable` column-0 label `text_transform` demo.
//!
//! Two identical two-row trees: the top paints plain, the bottom with
//! `TextTransform::Uppercase`. q/Esc quits. See
//! `examples/common/tree_table_text_transform_demo.rs` for the full
//! story.

#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::tui::run(common::tree_table_text_transform_demo::TreeTableTextTransformDemo::new())
}
