//! TUI runner for the Beekeeper-Studio-shaped SQL client showcase.
//!
//! Ctrl+K opens the command palette, Ctrl+N opens the New Connection
//! dialog, double-clicking (Enter on) a table in the sidebar opens a
//! results tab for it, and dropping a `.sql` file loads it into the
//! editor. `q`/Escape quits.
#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    let app = common::db_client_app::DbClientApp::new().with_os_nerd_fonts_guess();
    let config = app.config();
    quadraui::tui::shell_runner::run_with_shell(app, config)
}
