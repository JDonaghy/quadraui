//! Stacked small-button columns in a ribbon toolbar `Group`, on a
//! terminal — a `Large` "Paste" beside a three-row Cut/Copy/Painter
//! `ToolbarButton::Stack`, and a two-row Font block. See
//! `examples/common/toolbar_stack_demo.rs`'s module doc for the story.
//!
//! `gtk_toolbar_stack` runs the same `AppLogic` on GTK.
//!
//! - Left / Right   move focus between group children (column-major)
//! - Enter          fire the focused child
//! - click          fire any button
//! - q / Esc        quit
//!
//! ```sh
//! cargo run --example tui_toolbar_stack --features tui
//! ```

#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::tui::run(common::ToolbarStackDemo::new())
}
