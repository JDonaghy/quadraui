//! TUI runner for the `text_transform` style-token demo.
//!
//! Three identically-labelled ("save") buttons: the first paints plain,
//! the second with `TextTransform::Uppercase`, the third with
//! `TextTransform::Capitalize`. Tab/click to focus a button, Enter/Space/
//! click to activate it. q/Esc quits. See
//! `examples/common/text_transform_demo.rs` for the full story.

#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::tui::run(common::text_transform_demo::TextTransformDemo::new())
}
