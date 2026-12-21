//! A vim/VS Code text editor on the app layer, in the terminal.
//!
//! - click the editor (or Tab to it) to focus it, then type
//! - F2, or `:set keymap!` / `:set keymap=vscode` in vim's `:` prompt,
//!   switches between vim and VS Code keys; the status line shows which
//! - `QUADRAUI_EDITOR_DEMO_KEYMAP=vscode` starts with VS Code keys, the
//!   stand-in for an app's persisted `editor.keymap` setting
//! - `u` (vim Normal) / Ctrl-Z (VS Code) undoes
//! - Ctrl-Q quits
//!
//! ```sh
//! cargo run --example tui_editor_widget --features tui
//! ```

#[path = "common/editor_widget.rs"]
mod editor_widget;

/// The environment variable this example reads its startup keymap from,
/// in place of a real app's persisted setting. Unset starts with vim, the
/// demo's own default; any value other than `vim` (including a misspelling
/// such as `VIM`) starts with VS Code keys.
const STARTUP_KEYMAP_ENV: &str = "QUADRAUI_EDITOR_DEMO_KEYMAP";

fn main() -> Result<(), quadraui::RunError> {
    let demo = match std::env::var(STARTUP_KEYMAP_ENV) {
        Ok(keymap) => editor_widget::EditorDemo::with_startup_keymap(&keymap),
        Err(_) => editor_widget::EditorDemo::new(),
    };
    quadraui::app::run_tui(demo)
}
