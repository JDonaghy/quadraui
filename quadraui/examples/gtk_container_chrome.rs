//! `Container::chrome` + `quadraui::gtk::run` example.
//!
//! Four tiles — `None`/`Fill`/`Frame`/`Group` chrome side by side.
//!
//! - s        toggle the Frame tile's `selected` flag
//! - q / Esc  quit
//!
//! ```sh
//! cargo run --example gtk_container_chrome --features gtk
//! ```

#[path = "common/container_chrome.rs"]
mod container_chrome;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::gtk::run(container_chrome::ContainerChromeDemo::new())
}
