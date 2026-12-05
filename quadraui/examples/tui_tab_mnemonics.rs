//! `TabMnemonicsDemo` `AppLogic` + `quadraui::tui::run` example.
//!
//! `TabBar::mnemonics` turns on `MenuBar`'s own `&`-prefix Alt-activation
//! convention for tabs: `"&Overview"` / `"&Settings"` paint with their `O`
//! / `S` underlined, and `Alt+O` / `Alt+S` activate the matching tab via
//! `TabBar::find_alt_target` — a click on a tab does the same.
//!
//! ```sh
//! cargo run --example tui_tab_mnemonics --features tui
//! ```

#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::tui::run(common::TabMnemonicsDemo::new())
}
