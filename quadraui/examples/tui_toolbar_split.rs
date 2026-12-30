//! Split buttons (action body plus `▾` menu chevron) in a ribbon toolbar,
//! on a terminal. See `examples/common/toolbar_split_demo.rs`'s module
//! doc for the story.
//!
//! `gtk_toolbar_split` runs the same `AppLogic` on GTK.
//!
//! - click a body   run that button's action
//! - click a `▾`    request that button's menu
//! - q / Esc        quit
//!
//! ```sh
//! cargo run --example tui_toolbar_split --features tui
//! ```

#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::tui::run(common::ToolbarSplitDemo::new())
}
