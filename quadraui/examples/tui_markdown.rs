//! `Markdown` widget `AppLogic` + `quadraui::tui::run` example.
//!
//! Renders a fixed markdown document through the [`quadraui::Markdown`]
//! widget: a heading, a nested bullet list, a pipe table, a long
//! word-wrapped paragraph, a link, and a distinctive last line to verify
//! scrolling reaches the bottom of the document. See
//! `examples/common/markdown_demo.rs` for the full `AppLogic`.
//!
//! - mouse wheel scrolls the document
//! - click the link to see it reported
//! - q / Esc quits
//!
//! ```sh
//! cargo run --example tui_markdown --features tui
//! ```

#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::tui::run(common::MarkdownDemo::new())
}
