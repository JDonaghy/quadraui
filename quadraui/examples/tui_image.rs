//! Image + MenuBar leading-icon-slot `AppLogic` + `quadraui::tui::run`
//! example.
//!
//! With only the `tui` feature the logo PNG is not decoded, so it paints
//! the `Image` descriptor's fallback text instead (`[Q]`) — click a menu
//! item, q to quit.
//!
//! ```sh
//! cargo run --example tui_image --features tui
//! ```
//!
//! With `tui-images` the logo paints as real pixels through the Kitty
//! graphics protocol or Sixel (Windows Terminal 1.22+, foot), whichever
//! the terminal has, else as a half-block mosaic.
//! `QUADRAUI_TUI_GRAPHICS=off|kitty|sixel` forces the choice:
//!
//! ```sh
//! QUADRAUI_TUI_GRAPHICS=sixel cargo run --example tui_image --features tui-images
//! ```

#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::tui::run(common::ImageApp::new())
}
