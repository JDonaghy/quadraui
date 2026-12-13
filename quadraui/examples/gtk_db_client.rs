//! GTK runner for the Beekeeper-Studio-shaped SQL client showcase.
//!
//! Same app, same shortcuts, as `tui_db_client.rs` — the whole point of
//! `AppLogic`/`ShellApp` is that this file is the only GTK-specific code
//! the showcase needs.
#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    let app = common::db_client_app::DbClientApp::new();
    let config = app.config();
    quadraui::gtk::shell_runner::run_with_shell(app, config)
}
