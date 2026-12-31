//! `Markdown` widget `AppLogic` + `quadraui::gtk::run` example.
//!
//! Renders the same fixed markdown document as `tui_markdown` through the
//! [`quadraui::Markdown`] widget. See `examples/common/markdown_demo.rs`
//! for the full `AppLogic`.
//!
//! - mouse wheel scrolls the document
//! - click the link to see it reported
//! - q / Esc quits
//!
//! ```sh
//! cargo run --example gtk_markdown --features gtk
//! ```

#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::gtk::run(common::MarkdownDemo::new())
}
