//! `ButtonSize`/`ButtonSpec::size` `AppLogic` + `quadraui::tui::run` example.
//!
//! A `Toolbar` with a plain `Action` ("Open") alongside one whose
//! `spec.size` toggles between `ButtonSize::Normal` (icon + label
//! side by side) and `ButtonSize::Large` (icon above label, on its own
//! second row) — see `examples/common/toolbar_button_size_demo.rs`'s
//! module doc for the full story.
//!
//! TUI-only: `ButtonSize::Large`'s stacked layout is implemented in
//! `Toolbar`'s own cell-grid rasteriser (`primitives/toolbar/cell_paint.rs`)
//! only, per "one backend per issue" — no `gtk_toolbar_button_size`
//! pairing in this issue.
//!
//! - l          toggle the "New" button's size
//! - click      fire either button's action
//! - q / Esc    quit
//!
//! ```sh
//! cargo run --example tui_toolbar_button_size --features tui
//! ```

#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::tui::run(common::ToolbarButtonSizeDemo::new())
}
