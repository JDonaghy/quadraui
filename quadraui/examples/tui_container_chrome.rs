//! `Container::chrome` + `quadraui::tui::run` example.
//!
//! Four tiles — `None`/`Fill`/`Frame`/`Group` chrome side by side.
//!
//! - s        toggle the Frame tile's `selected` flag
//! - q / Esc  quit
//!
//! ```sh
//! cargo run --example tui_container_chrome --features tui
//! ```

#[path = "common/container_chrome.rs"]
mod container_chrome;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::tui::run(container_chrome::ContainerChromeDemo::new())
}
