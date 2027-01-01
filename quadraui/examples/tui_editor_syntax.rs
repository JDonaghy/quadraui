//! Tree-sitter syntax highlighting on the app-layer `EditorWidget`.
//!
//! Two sessions, a Rust one and a SQL one, each attached to its own
//! `SyntaxLanguage` through `EditorWidget::with_language` — no
//! hand-written keyword list (contrast `tui_editor_widget`'s highlighter
//! closure): every keyword, string literal and comment renders through a
//! `quadraui::Theme` colour, mapped from the parser's own scope names.
//! Click either editor (or Tab) to focus it, then type or `u` (undo) —
//! the highlighting stays correct because `quadraui-editor` keeps the
//! attached parse tree in sync on every edit.
//!
//! The Rust sample's `fn main() { … }` body is one indent-derived fold:
//! its gutter shows a trailing `-` (open but foldable); clicking that
//! cell, or `za` with the cursor on the header, closes it to a `+` and
//! collapses the body into the header row.
//!
//! ```sh
//! cargo run --example tui_editor_syntax --features tui,syntax
//! ```

use quadraui::app::{EditorInput, EditorWidget};
use quadraui::prelude::*;
use quadraui_syntax::SyntaxLanguage;

pub const RUST_ID: &str = "rust-editor";
pub const SQL_ID: &str = "sql-editor";

fn main() -> Result<(), quadraui::RunError> {
    quadraui::app::run_tui(SyntaxDemo::new())
}

pub const RUST_SAMPLE: &str =
    "fn main() {\n    let greeting = \"hello\";\n    println!(\"{greeting}\");\n}\n";
pub const SQL_SAMPLE: &str = "SELECT name FROM users\nWHERE status = 'active';\n";

pub struct SyntaxDemo {
    pub rust: EditorWidget,
    pub sql: EditorWidget,
}

#[derive(Clone, Debug)]
pub enum Msg {
    Rust(EditorInput),
    Sql(EditorInput),
}

impl Default for SyntaxDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl SyntaxDemo {
    pub fn new() -> Self {
        Self {
            rust: EditorWidget::vim(RUST_ID, RUST_SAMPLE).with_language(SyntaxLanguage::Rust),
            sql: EditorWidget::vim(SQL_ID, SQL_SAMPLE).with_language(SyntaxLanguage::Sql),
        }
    }
}

/// `Ctrl-Q` quits from either editor's input, same as `tui_editor_widget`.
fn quits(input: &EditorInput) -> bool {
    matches!(input.as_key(), Some((Key::Char('q' | 'Q'), mods)) if mods.ctrl)
}

impl View for SyntaxDemo {
    type Msg = Msg;

    fn view(&self) -> Node<Msg> {
        // `.fixed` takes surface-native pixels, not terminal rows (see
        // `layout::stack::quantise_vertical`'s own doc): one TUI row is
        // `layout::stack::NOMINAL_CELL_PX_HEIGHT` (16) of those, so `16`/
        // `96` below are 1 row and 6 rows respectively — enough for both
        // sample lines of each editor plus its own line-number gutter.
        column([
            text("Rust (tab to focus; type, u to undo)")
                .id("rust-label")
                .fixed(16),
            self.rust.node(Msg::Rust).fixed(96),
            text("SQL").id("sql-label").fixed(16),
            self.sql.node(Msg::Sql).fixed(96),
        ])
    }

    fn update(&mut self, msg: Msg) -> Command {
        match msg {
            Msg::Rust(input) => {
                if quits(&input) {
                    return Command::Exit;
                }
                self.rust.update(input);
            }
            Msg::Sql(input) => {
                if quits(&input) {
                    return Command::Exit;
                }
                self.sql.update(input);
            }
        }
        Command::None
    }
}
