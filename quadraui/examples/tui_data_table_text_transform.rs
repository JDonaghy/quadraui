//! TUI runner for the `DataTable` header/cell `text_transform` demo.
//!
//! Two identical two-column, two-row tables: the top paints plain, the
//! bottom with `TextTransform::Uppercase`. q/Esc quits. See
//! `examples/common/data_table_text_transform_demo.rs` for the full
//! story.

#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::tui::run(common::data_table_text_transform_demo::DataTableTextTransformDemo::new())
}
