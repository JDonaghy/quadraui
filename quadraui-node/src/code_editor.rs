//! `@quadraui/node/app`'s `CodeEditor`/`Document`: a persistent
//! `quadraui::app::EditorWidget` session (the real vim/VS Code keymap
//! engine, undo, and the built-in `:`/`/`/`?` command line — see that
//! type's own module doc) exposed as a standalone napi-rs class.
//!
//! Unlike every other module in this crate, [`CodeEditorHandle`] has no
//! dependency on [`QuiApp`]'s own `TuiDriver`/`BindingHost` machinery: a
//! `Document`'s real state is this widget, not anything on the headless
//! render pipeline. `js/app/codeEditor.ts`'s `CodeEditor()` builder renders
//! [`CodeEditorHandle::descriptor_json`]'s result as the same `"editor"`
//! wire leaf `js/app/nodes.ts`'s `Editor()` already builds by hand (same
//! `quadraui::primitives::editor::Editor` fields, serialized straight off
//! that real struct instead of hand-assembled) — painting is unchanged
//! from that builder's own native leaf; only where the descriptor's data
//! comes from differs. Keyboard input reaches [`CodeEditorHandle::handle_event`]
//! the same way `Editor()`'s own doc prescribes for a "typed-in buffer":
//! as the plain top-level `KeyPressed`/`CharTyped` `AppOptions.onEvent`
//! already delivers for a focused, unclaimed key — `codeEditor.ts`'s
//! `Document.handleKey` is that recipe, packaged.
//!
//! **Pointer/scroll input is deliberately out of scope here.**
//! `EditorInput`'s `Place`/`SelectWord`/`Scroll` variants have no public
//! constructor outside `quadraui::app::editor`'s own private `input_for`
//! dispatch (only `EditorInput::key` is public) — a mouse-driven
//! `CodeEditor` needs a follow-up issue adding one. quadraui#3273's own
//! acceptance bar (type, undo, Alt-M mode switch, `:s`, `:w`) is
//! keyboard-only, so this binding is too.

use napi::bindgen_prelude::*;
use napi_derive::napi;
use serde_json::{json, Value as JsonValue};

use quadraui::app::quadraui_editor::{VimKeymap, VsCodeKeymap};
use quadraui::app::{EditorInput, EditorWidget};
use quadraui::event::{Key, Rect, UiEvent};
use quadraui::types::Modifiers;
use quadraui_text::Effect;

/// The fixed internal [`quadraui::types::WidgetId`] every [`CodeEditorHandle`]
/// is addressed by. Never seen by JS: `codeEditor.ts`'s `CodeEditor()`
/// overwrites `descriptorJson()`'s own `id` field with the real wire node
/// id on every render, the same way `Editor()` does for its hand-built
/// payload.
const HANDLE_ID: &str = "code-editor";

fn keymap_error(got: &str) -> Error {
    Error::new(
        Status::InvalidArg,
        format!("keymap must be \"vim\" or \"vscode\", got {got:?}"),
    )
}

/// `key`/`mods` for the `Key` input [`CodeEditorHandle::handle_event`]
/// feeds `EditorWidget::update` — `None` for any `event` that isn't a
/// `KeyPressed`/`CharTyped` `UiEvent` (a pointer/scroll/focus/etc. event
/// `handle_event` has nothing to do with; see this module's own doc).
fn key_input_for(event: &JsonValue) -> Option<(Key, Modifiers)> {
    let ui: UiEvent = serde_json::from_value(event.clone()).ok()?;
    match ui {
        UiEvent::KeyPressed { key, modifiers, .. } => Some((key, modifiers)),
        UiEvent::CharTyped(c) => Some((Key::Char(c), Modifiers::default())),
        _ => None,
    }
}

fn selection_json(widget: &EditorWidget) -> JsonValue {
    let Some(selections) = widget.selections() else {
        return JsonValue::Null;
    };
    let primary = selections.primary();
    json!({
        "anchor": { "line": primary.anchor.line, "col": primary.anchor.col },
        "head": { "line": primary.head.line, "col": primary.head.col },
    })
}

fn host_command_json(name: String, args: Vec<String>) -> JsonValue {
    json!({ "name": name, "args": args })
}

#[napi]
pub struct CodeEditorHandle {
    widget: EditorWidget,
}

#[napi]
impl CodeEditorHandle {
    /// A fresh session on `text`, driven by `keymap` (`"vim"` or
    /// `"vscode"`, defaulting to `"vim"`).
    #[napi(constructor)]
    pub fn new(text: String, keymap: Option<String>) -> Result<Self> {
        let widget = match keymap.as_deref().unwrap_or("vim") {
            "vim" => EditorWidget::vim(HANDLE_ID, &text),
            "vscode" => EditorWidget::vscode(HANDLE_ID, &text),
            other => return Err(keymap_error(other)),
        };
        Ok(Self { widget })
    }

    /// The document's whole text.
    #[napi]
    pub fn text(&self) -> String {
        self.widget.text()
    }

    /// Replaces the whole document's text in one undo step — see
    /// `EditorWidget::set_text`.
    #[napi(js_name = "setText")]
    pub fn set_text(&mut self, text: String) {
        self.widget.set_text(&text);
    }

    /// `{anchor: {line, col}, head: {line, col}}` for the primary
    /// selection (a collapsed one is just a cursor, `anchor == head`).
    #[napi]
    pub fn selection(&self) -> serde_json::Value {
        selection_json(&self.widget)
    }

    /// The primary cursor's character offset from the start of the
    /// document — see `EditorWidget::cursor_offset`.
    #[napi(js_name = "cursorOffset")]
    pub fn cursor_offset(&self) -> u32 {
        self.widget.cursor_offset() as u32
    }

    /// The keymap's current mode label (`"Normal"`, `"Insert"`, `"Command"`
    /// while the built-in `:` line is open, …) — see
    /// `EditorWidget::mode_label`.
    #[napi(js_name = "modeLabel")]
    pub fn mode_label(&self) -> String {
        self.widget.mode_label().to_string()
    }

    /// The active keymap's name: `"vim"` or `"vscode"`.
    #[napi(js_name = "keymapName")]
    pub fn keymap_name(&self) -> String {
        self.widget.keymap_name().to_string()
    }

    /// Swaps the active keymap, keeping selections — `"vim"` or
    /// `"vscode"`. A no-op (`EditorWidget::set_keymap` is called
    /// regardless) when `keymap` already names the active one.
    #[napi(js_name = "setKeymap")]
    pub fn set_keymap(&mut self, keymap: String) -> Result<()> {
        match keymap.as_str() {
            "vim" => self
                .widget
                .set_keymap(Box::new(VimKeymap::new(Default::default()))),
            "vscode" => self
                .widget
                .set_keymap(Box::new(VsCodeKeymap::new(Default::default()))),
            other => return Err(keymap_error(other)),
        }
        Ok(())
    }

    /// Informs the session of the real rendered viewport size, in cells —
    /// see `EditorWidget::set_viewport_size`. Optional: scroll-to-cursor
    /// behaves reasonably without it (a 200-line floor keeps
    /// `descriptorJson` painting a full first frame), this just sharpens
    /// it once the host knows its own layout.
    #[napi(js_name = "setViewportSize")]
    pub fn set_viewport_size(&mut self, rows: u32, cols: u32) {
        self.widget.set_viewport_size(rows as usize, cols as usize);
    }

    /// The `quadraui::primitives::editor::Editor` descriptor for the
    /// session's current state, serialized straight off that struct — the
    /// same fields `Editor()` (`js/app/nodes.ts`) hand-assembles into its
    /// own `editor` wire payload. The caller (`codeEditor.ts`) overwrites
    /// `id` with the real wire node id before handing it to the renderer.
    #[napi(js_name = "descriptorJson")]
    pub fn descriptor_json(&self) -> Result<serde_json::Value> {
        let descriptor = self.widget.descriptor(Rect::default());
        serde_json::to_value(descriptor)
            .map_err(|err| Error::new(Status::GenericFailure, err.to_string()))
    }

    /// Feeds one app-level `UiEvent` (as `AppOptions.onEvent`/the test
    /// harness's own event payload already shapes it) into the session —
    /// a no-op reporting `consumed: false` for anything other than a
    /// `KeyPressed`/`CharTyped`. Diffs the session's text/selection/mode
    /// before and after so the caller can fire exactly the semantic
    /// events that actually changed:
    ///
    /// ```text
    /// {
    ///   consumed: bool,
    ///   textChanged: bool, text: string,
    ///   selectionChanged: bool, selection: Selection,
    ///   modeChanged: bool, mode: string,
    ///   commands: [{name, args}],      // a submitted ":" line's own
    ///                                  // unhandled Effect::HostCommand —
    ///                                  // the "command" event (e.g. ":w")
    ///   hostCommands: [{name, args}],  // HostCommand routed straight to
    ///                                  // EditorHost::unknown_command,
    ///                                  // bypassing the command line —
    ///                                  // the "host_command" event
    ///   message: string | null,
    /// }
    /// ```
    #[napi(js_name = "handleEvent")]
    pub fn handle_event(&mut self, event: serde_json::Value) -> Result<serde_json::Value> {
        let Some((key, mods)) = key_input_for(&event) else {
            return Ok(json!({ "consumed": false }));
        };
        let text_before = self.widget.text();
        let mode_before = self.widget.mode_label().to_string();
        let selection_before = selection_json(&self.widget);

        let effects = self.widget.update(EditorInput::key(key, mods));
        let host_commands = self.widget.take_host_commands();

        let mut commands = Vec::new();
        for effect in effects {
            if let Effect::HostCommand(name, args) = effect {
                commands.push(host_command_json(name, args));
            }
        }
        let host_commands: Vec<JsonValue> = host_commands
            .into_iter()
            .map(|(name, args)| host_command_json(name, args))
            .collect();

        let text_after = self.widget.text();
        let mode_after = self.widget.mode_label().to_string();
        let selection_after = selection_json(&self.widget);

        Ok(json!({
            "consumed": true,
            "textChanged": text_after != text_before,
            "text": text_after,
            "selectionChanged": selection_after != selection_before,
            "selection": selection_after,
            "modeChanged": mode_after != mode_before,
            "mode": mode_after,
            "commands": commands,
            "hostCommands": host_commands,
            "message": self.widget.message(),
        }))
    }
}
