//! A vim/VS Code text editor on the app layer, in the terminal.
//!
//! - click the editor (or Tab to it) to focus it, then type
//! - F2 switches between vim and VS Code keys
//! - `u` (vim Normal) / Ctrl-Z (VS Code) undoes
//! - Ctrl-Q quits
//!
//! ```sh
//! cargo run --example tui_editor_widget --features tui
//! ```

#[path = "common/editor_widget.rs"]
mod editor_widget;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::app::run_tui(editor_widget::EditorDemo::new())
}
