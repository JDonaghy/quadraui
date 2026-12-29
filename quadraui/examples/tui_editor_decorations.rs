//! `EditorWidget` painting `quadraui_editor::decorations` — a diagnostic,
//! a git gutter sign and a bracket-match highlight — and shifting them
//! with an edit. See `examples/common/editor_decorations.rs` for the
//! shape.
//!
//! ```sh
//! cargo run --example tui_editor_decorations --features tui
//! ```

#[path = "common/editor_decorations.rs"]
mod editor_decorations;

fn main() -> Result<(), quadraui::RunError> {
    quadraui::app::run_tui(editor_decorations::EditorDecorationsDemo::new())
}
