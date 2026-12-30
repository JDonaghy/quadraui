//! `EditorWidget` embedded in a plain `AppLogic` host — no `View`/
//! `FrameTree` of its own. See `examples/common/editor_embed_demo.rs`
//! for the shape: `EditorWidget::handle_ui_event` is the one call a host
//! like this needs to route every event, and `EditorWidget::find` drives
//! find with no keymap of its own to reach through.
//!
//! - File/Open     cycle between two sample buffers
//! - File/Save     the host reads `EditorWidget::text` itself
//! - Edit/Find     find the next "e"
//! - View/Toggle   switch vim/VS Code keys
//! - Ctrl-Q        quit
//!
//! ```sh
//! cargo run --example tui_editor_embed --features tui
//! ```

#[path = "common/editor_embed_demo.rs"]
mod editor_embed_demo;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::tui::run(editor_embed_demo::EditorEmbedApp::new())
}
