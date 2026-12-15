//! Windows runner for the Beekeeper-Studio-shaped SQL client showcase.
//! Same `DbClientApp` `ShellApp` impl `tui_db_client.rs`/`gtk_db_client.rs`/
//! `macos_db_client.rs` already share; only the runner call differs.
#[path = "common/mod.rs"]
mod common;

fn main() -> Result<(), quadraui::RunError> {
    let app = common::db_client_app::DbClientApp::new();
    let config = app.config();
    quadraui::win::shell_runner::run_with_shell(app, config)
}
