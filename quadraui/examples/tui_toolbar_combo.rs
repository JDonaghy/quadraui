//! Dropdown combos (Font, Size, Number format) in a toolbar, on a
//! terminal. See `examples/common/toolbar_combo_demo.rs`'s module doc for
//! the story.
//!
//! `gtk_toolbar_combo` runs the same `AppLogic` on GTK.
//!
//! - click a combo      open its list; click a row to choose it
//! - type on Size       edit the size; Enter commits it
//! - q / Esc            quit
//!
//! ```sh
//! cargo run --example tui_toolbar_combo --features tui
//! ```

#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::tui::run(common::ToolbarComboDemo::new())
}
