//! `Ribbon` `AppLogic` + `quadraui::tui::run` example.
//!
//! Smoke-tests a `TabBar` stacked over a per-tab `Toolbar` through the
//! `Ribbon` composite: switching tabs swaps which toolbar row paints,
//! and both rows route clicks through the one widget's own `Interactive`
//! impl.
//!
//! - Click a tab            switch to its toolbar
//! - Click a toolbar button run that action (updates the status line)
//! - q / Esc                quit
//!
//! ```sh
//! cargo run --example tui_ribbon --features tui
//! ```

#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::tui::run(common::RibbonDemo::new())
}
