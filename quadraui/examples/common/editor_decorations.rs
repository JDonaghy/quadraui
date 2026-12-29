//! A single [`EditorWidget`], pre-seeded with one diagnostic, one git
//! gutter sign and a cursor parked on a bracket pair, showing
//! `quadraui_editor::decorations` painted through the widget — and that
//! every one of them shifts with an edit made above it.
//!
//! - `O` then Escape (vim Normal) opens a new, empty line above the
//!   cursor's own line; every decoration below it moves down by one
//!   line along with the text it's anchored to
//! - Ctrl-Q quits
//!
//! ```sh
//! cargo run --example tui_editor_decorations --features tui
//! ```

use quadraui::app::{EditorInput, EditorWidget};
use quadraui::prelude::*;
use quadraui_editor::{Diagnostic, DiagnosticSeverity, GitLineStatus, GutterSign};
use quadraui_text::{Pos, Range};

/// The id the editor is addressed by.
pub const EDITOR_ID: &str = "editor";

/// The text the editor opens with.
pub const SAMPLE: &str = "fn main() {\n    let bad = 1;\n    let ok = 2;\n}";

pub struct EditorDecorationsDemo {
    pub editor: EditorWidget,
}

#[derive(Clone, Debug)]
pub enum Msg {
    Editor(EditorInput),
}

impl Default for EditorDecorationsDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl EditorDecorationsDemo {
    pub fn new() -> Self {
        let mut editor = EditorWidget::vim(EDITOR_ID, SAMPLE);
        // "bad" on line 1, columns 8..11.
        editor.decorations_mut().diagnostics.insert(
            Range::new(Pos::new(1, 8), Pos::new(1, 11)),
            Diagnostic {
                severity: DiagnosticSeverity::Error,
                message: "unused variable".into(),
            },
        );
        // Line 2's own whole-line range, the gutter-sign convention —
        // see `quadraui_editor::decorations`'s own module doc.
        editor.decorations_mut().gutter_signs.insert(
            Range::new(Pos::new(2, 0), Pos::new(3, 0)),
            GutterSign {
                status: GitLineStatus::Modified,
            },
        );
        // Parks the cursor on line 0's own `{` — `Editor::bracket_match_positions`
        // is a pure function of the cursor position, recomputed fresh
        // every frame with no seeding of its own needed.
        editor.update(EditorInput::place(0, 10, false));
        Self { editor }
    }

    /// The status line: the keymap/mode indicator, cursor position and
    /// the last editor message.
    pub fn status(&self) -> String {
        let pos = self
            .editor
            .selections()
            .map(|s| s.primary().head)
            .unwrap_or_default();
        let message = self
            .editor
            .message()
            .map(|m| format!("  {m}"))
            .unwrap_or_default();
        format!(
            " {}  Ln {}, Col {}   O: open a line above   Ctrl-Q quit{message}",
            self.editor.keymap_indicator(),
            pos.line + 1,
            pos.col + 1,
        )
    }
}

impl View for EditorDecorationsDemo {
    type Msg = Msg;

    fn view(&self) -> Node<Msg> {
        column([
            self.editor.node(Msg::Editor),
            text(self.status()).id("status"),
        ])
    }

    fn update(&mut self, msg: Msg) -> Command {
        let Msg::Editor(input) = msg;
        if let Some((Key::Char('q' | 'Q'), mods)) = input.as_key() {
            if mods.ctrl {
                return Command::Exit;
            }
        }
        self.editor.update(input);
        Command::None
    }
}
