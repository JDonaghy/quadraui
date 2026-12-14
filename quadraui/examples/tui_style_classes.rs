//! TUI runner for the Rust-native style-classes pilot.
//!
//! "Save"/"Apply" apply an app-defined `"primary"` style class with its
//! own `hover` branch; "Cancel" stays unclassed for contrast. Tab/click
//! to focus a button, Enter/Space/click to activate it, hover "Save" or
//! "Apply" to see the class's own hover branch tint the bracket colour.
//! q/Esc quits. See `examples/common/style_classes_demo.rs` for the full
//! story.

#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::tui::run(common::style_classes_demo::StyleClassesDemo::new())
}
