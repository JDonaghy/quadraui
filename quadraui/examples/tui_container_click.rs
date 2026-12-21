//! Clickable containers on the app layer, in the terminal: a row of file
//! tiles that each answer a click as a whole.
//!
//! - click a tile's icon, caption or padding to select it
//! - double-click a tile to open it
//! - the star button inside a tile keeps its own click
//! - `q` quits
//!
//! ```sh
//! cargo run --example tui_container_click --features tui
//! ```

#[path = "common/container_click.rs"]
mod container_click;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::app::run_tui(container_click::Gallery::default())
}
