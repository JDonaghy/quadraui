//! Cascading style context demo: `CascadeTitlebarApp` + `quadraui::tui::run`.
//!
//! A taller title-bar row sets one `quadraui::StyleContext` (surface,
//! foreground, row height, center align, a doubled gap) and hands it
//! down to a label, a decorative swatch and a close button, which centre
//! on the cross axis purely from the context's own `align`.
//!
//! - Tab / Enter / Space   focus + activate the close button
//! - click the close button toggles the status message
//! - q / Esc               quit
//!
//! ```sh
//! cargo run --example tui_cascade_titlebar --features tui
//! ```

#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::tui::run(common::cascade_titlebar::CascadeTitlebarApp::new())
}
