//! A text editor app on the app layer: one [`EditorWidget`] above a
//! status line.
//!
//! The editor starts with vim keys unless [`STARTUP_KEYMAP_ENV`] names a
//! different one — the pattern an app resolving its own persisted
//! `quadraui_editor::keymap::KEYMAP_SETTING_KEY` setting once at launch
//! copies, this demo's stand-in for a settings file. F2, `keymap.toggle`
//! applied through [`EditorWidget::apply_keymap_command`], switches
//! between vim and VS Code keys over the same text and cursor for the
//! rest of the session only — it never touches [`STARTUP_KEYMAP_ENV`], the
//! same way a real app's runtime toggle never rewrites its persisted
//! setting. F3 toggles soft word-wrap. Click the editor (or Tab to it) to
//! give it keyboard focus. Undo is `u` in vim's Normal mode and Ctrl-Z in
//! VS Code. Ctrl-Q quits. Rust keywords are highlighted through the
//! widget's highlighter hook.

use quadraui::app::{EditorInput, EditorWidget};
use quadraui::prelude::*;
use quadraui::{EditorStyle, EditorStyledSpan, NamedKey};

/// The id the editor is addressed by.
pub const EDITOR_ID: &str = "editor";

/// The text the editor opens with.
pub const SAMPLE: &str =
    "fn main() {\n    let greeting = \"hello\";\n    println!(\"{greeting}\");\n}\n";

/// The environment variable this demo reads its startup keymap from, in
/// place of a real app's persisted setting — see
/// [`EditorWidget::new_with_startup_keymap`]. Unset (the common case)
/// starts with vim, this demo's own default.
pub const STARTUP_KEYMAP_ENV: &str = "QUADRAUI_EDITOR_DEMO_KEYMAP";

const KEYWORDS: &[&str] = &["fn", "let", "mut", "pub", "struct", "impl", "use", "return"];

pub struct EditorDemo {
    pub editor: EditorWidget,
}

#[derive(Clone, Debug)]
pub enum Msg {
    Editor(EditorInput),
}

impl Default for EditorDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl EditorDemo {
    pub fn new() -> Self {
        let startup_keymap = std::env::var(STARTUP_KEYMAP_ENV).unwrap_or_else(|_| {
            quadraui::app::quadraui_editor::keymap::VIM_KEYMAP_NAME.to_string()
        });
        Self {
            editor: EditorWidget::new_with_startup_keymap(EDITOR_ID, SAMPLE, &startup_keymap)
                .with_highlighter(highlight_keywords),
        }
    }

    /// The status line: keymap, mode, cursor position and key hints —
    /// or, while the built-in `:`/`/`/`?` prompt is open, the prompt's
    /// own line (its glyph plus whatever's been typed so far).
    pub fn status(&self) -> String {
        if let (Some(kind), Some(input)) = (self.editor.prompt_kind(), self.editor.prompt_input()) {
            return format!(" {}{input}", kind.glyph());
        }
        let mode = self.editor.mode_label();
        let mode = match mode.as_str() {
            "" => "Normal",
            mode => mode,
        };
        let pos = self
            .editor
            .selections()
            .map(|s| s.primary().head)
            .unwrap_or_default();
        let mode = if self.editor.keymap_name() == "vim" {
            format!(" -- {mode} --")
        } else {
            String::new()
        };
        let wrap = if self.wrap() { " [wrap]" } else { "" };
        format!(
            " [{}]{mode}{wrap}  Ln {}, Col {}   F2 keymap  F3 wrap  Ctrl-Q quit",
            self.editor.keymap_name(),
            pos.line + 1,
            pos.col + 1,
        )
    }

    fn wrap(&self) -> bool {
        self.editor
            .session()
            .view(self.editor.view_id())
            .is_some_and(|v| v.wrap())
    }

    /// F2's binding: the same `keymap.toggle` command id a palette/menu
    /// item or `:set keymap!` reaches [`EditorWidget::apply_keymap_command`]
    /// through — see this module's own doc comment.
    fn toggle_keymap(&mut self) {
        self.editor.apply_keymap_command(
            quadraui::app::quadraui_editor::keymap::KEYMAP_TOGGLE_COMMAND,
            &[],
        );
    }

    fn toggle_wrap(&mut self) {
        let view_id = self.editor.view_id();
        if let Some(view) = self.editor.session_mut().view_mut(view_id) {
            let wrap = !view.wrap();
            view.set_wrap(wrap);
        }
    }
}

impl View for EditorDemo {
    type Msg = Msg;

    fn view(&self) -> Node<Msg> {
        column([
            self.editor.node(Msg::Editor),
            text(self.status()).id("status"),
        ])
    }

    fn update(&mut self, msg: Msg) -> Command {
        let Msg::Editor(input) = msg;
        match input.as_key() {
            Some((Key::Char('q' | 'Q'), mods)) if mods.ctrl => return Command::Exit,
            Some((Key::Named(NamedKey::F(2)), _)) => {
                self.toggle_keymap();
                return Command::None;
            }
            Some((Key::Named(NamedKey::F(3)), _)) => {
                self.toggle_wrap();
                return Command::None;
            }
            _ => {}
        }
        self.editor.update(input);
        Command::None
    }
}

/// Colours every Rust keyword in `line`.
fn highlight_keywords(_line: usize, text: &str) -> Vec<EditorStyledSpan> {
    let mut spans = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices().chain([(text.len(), ' ')]) {
        let word = c.is_alphanumeric() || c == '_';
        match (word, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                if KEYWORDS.contains(&&text[s..i]) {
                    spans.push(EditorStyledSpan {
                        start_byte: s,
                        end_byte: i,
                        style: EditorStyle {
                            fg: Color::rgb(198, 120, 221),
                            bg: None,
                            bold: true,
                            italic: false,
                            font_scale: 1.0,
                        },
                    });
                }
                start = None;
            }
            _ => {}
        }
    }
    spans
}
