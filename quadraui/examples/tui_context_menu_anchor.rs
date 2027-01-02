//! `ContextMenuAnchorDemo` `AppLogic` + `quadraui::tui::run` example.
//!
//! Two one-row triggers, "Top" and "Bottom", each open a rect-anchored
//! `Below`-placed context menu against their own bounds — "Bottom" has
//! no room underneath, so its menu auto-flips `Above`. Either way the
//! popup's painted border ring sits flush against the trigger's own row
//! instead of covering it.
//!
//! ```sh
//! cargo run --example tui_context_menu_anchor --features tui
//! ```

#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::tui::run(common::ContextMenuAnchorDemo::new())
}
