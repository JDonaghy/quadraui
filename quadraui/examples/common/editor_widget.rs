//! A text editor app on the app layer: one [`EditorWidget`] above a
//! status line.
//!
//! The editor starts with vim keys unless the example's
//! `QUADRAUI_EDITOR_DEMO_KEYMAP` environment variable names a
//! different one — the pattern an app resolving its own persisted
//! `quadraui_editor::keymap::KEYMAP_SETTING_KEY` setting once at launch
//! copies, this demo's stand-in for a settings file. F2, `keymap.toggle`
//! applied through [`EditorWidget::apply_keymap_command`], switches
//! between vim and VS Code keys over the same text and cursor for the
//! rest of the session only — it never touches that variable, the
//! same way a real app's runtime toggle never rewrites its persisted
//! setting. Typing `:set keymap=vscode`, `:set keymap!` or `:set keymap?`
//! in vim's `:` prompt reaches the same method, and the status line shows
//! the result through [`EditorWidget::keymap_indicator`]. F3 toggles
//! soft word-wrap and F4 toggles the line-number gutter, both through
//! [`EditorWidget::apply_view_option_command`] — the same thing
//! `:set wrap!`/`:set number!` (or `:set nowrap`/`:set nonumber`, `:set
//! wrap`/`:set number`, `:set wrap?`/`:set number?`) do from the `:`
//! prompt; unlike `keymap`, [`EditorWidget`] applies `wrap`/`number`
//! straight to itself either way, so [`Self::route_host_commands`] has
//! nothing left to do for those two ids by the time it sees them — it
//! only exists here for `keymap`. Click the editor (or Tab to it) to
//! give it keyboard focus. Undo is `u` in vim's Normal mode and Ctrl-Z
//! in VS Code. Ctrl-Q quits. Rust keywords are highlighted through the
//! widget's highlighter hook.

use quadraui::app::{EditorInput, EditorWidget};
use quadraui::prelude::*;
use quadraui::{EditorStyle, EditorStyledSpan, NamedKey};

/// The id the editor is addressed by.
pub const EDITOR_ID: &str = "editor";

/// The text the editor opens with.
pub const SAMPLE: &str =
    "fn main() {\n    let greeting = \"hello\";\n    println!(\"{greeting}\");\n}\n";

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
    /// The demo starting with vim keys, its own default.
    pub fn new() -> Self {
        Self::with_startup_keymap(quadraui::app::quadraui_editor::keymap::VIM_KEYMAP_NAME)
    }

    /// The demo starting with `startup_keymap` resolved through
    /// [`EditorWidget::new_with_startup_keymap`]: `"vim"` starts with vim
    /// keys, any other value with VS Code keys.
    pub fn with_startup_keymap(startup_keymap: &str) -> Self {
        Self {
            editor: EditorWidget::new_with_startup_keymap(EDITOR_ID, SAMPLE, startup_keymap)
                .with_highlighter(highlight_keywords),
        }
    }

    /// The status line: the keymap indicator
    /// ([`EditorWidget::keymap_indicator`], e.g. `[vim] -- Insert --`),
    /// cursor position, key hints and the last editor message (such as
    /// `keymap=vim` for `:set keymap?`) — or, while the built-in `:`/`/`/`?`
    /// prompt is open, the prompt's own line (its glyph plus whatever's
    /// been typed so far).
    pub fn status(&self) -> String {
        if let (Some(kind), Some(input)) = (self.editor.prompt_kind(), self.editor.prompt_input()) {
            return format!(" {}{input}", kind.glyph());
        }
        let pos = self
            .editor
            .selections()
            .map(|s| s.primary().head)
            .unwrap_or_default();
        let wrap = if self.wrap() { " [wrap]" } else { "" };
        let message = self
            .editor
            .message()
            .map(|m| format!("  {m}"))
            .unwrap_or_default();
        format!(
            " {}{wrap}  Ln {}, Col {}   F2 keymap  F3 wrap  F4 number  Ctrl-Q quit{message}",
            self.editor.keymap_indicator(),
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

    /// Routes every `Effect::HostCommand` the editor left for the host —
    /// the ones [`EditorWidget::update`] returns (a submitted `:set
    /// keymap=vscode`, `:set keymap!`, `:set keymap?`) and the ones the
    /// keymap sent straight to the host ([`EditorWidget::take_host_commands`])
    /// — through [`EditorWidget::apply_keymap_command`]. `view.number`/
    /// `view.wrap` also drain through `take_host_commands` here, but
    /// [`EditorWidget`] has already applied each to itself by the time
    /// this runs (see [`EditorWidget::apply_view_option_command`]'s own
    /// doc), so `apply_keymap_command` — the only thing this loop calls —
    /// just answers `None` for those two and moves on; a host with more
    /// than one `EditorWidget` would instead call
    /// `apply_view_option_command` here to mirror the change onto its
    /// other editors, the way this demo's single editor never needs to.
    fn route_host_commands(&mut self, effects: Vec<quadraui_text::Effect>) {
        let returned = effects.into_iter().filter_map(|effect| match effect {
            quadraui_text::Effect::HostCommand(name, args) => Some((name, args)),
            _ => None,
        });
        let commands: Vec<_> = returned.chain(self.editor.take_host_commands()).collect();
        for (name, args) in commands {
            self.editor.apply_keymap_command(&name, &args);
        }
    }

    /// F2's binding: the same `keymap.toggle` command id `:set keymap!`
    /// surfaces, applied through [`EditorWidget::apply_keymap_command`]
    /// just as [`Self::route_host_commands`] applies the ex form.
    fn toggle_keymap(&mut self) {
        self.editor.apply_keymap_command(
            quadraui::app::quadraui_editor::keymap::KEYMAP_TOGGLE_COMMAND,
            &[],
        );
    }

    /// F3's binding: the same `view.wrap` command id `:set wrap!` surfaces,
    /// applied through [`EditorWidget::apply_view_option_command`].
    fn toggle_wrap(&mut self) {
        self.editor.apply_view_option_command(
            quadraui::app::quadraui_editor::view_option::VIEW_WRAP_COMMAND,
            &["toggle".to_string()],
        );
    }

    /// F4's binding: the same `view.number` command id `:set number!`
    /// surfaces, applied through [`EditorWidget::apply_view_option_command`].
    fn toggle_number(&mut self) {
        self.editor.apply_view_option_command(
            quadraui::app::quadraui_editor::view_option::VIEW_NUMBER_COMMAND,
            &["toggle".to_string()],
        );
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
            Some((Key::Named(NamedKey::F(4)), _)) => {
                self.toggle_number();
                return Command::None;
            }
            _ => {}
        }
        let effects = self.editor.update(input);
        self.route_host_commands(effects);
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
