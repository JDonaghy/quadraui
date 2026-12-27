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

use std::cell::RefMut;

use napi::bindgen_prelude::*;
use napi_derive::napi;
use serde_json::{json, Value as JsonValue};

use quadraui::app::quadraui_editor::{
    Document, DocumentId, Keymap, UndoKind, VimKeymap, VsCodeKeymap,
};
use quadraui::app::{EditorInput, EditorWidget};
use quadraui::event::{Key, Rect, UiEvent};
use quadraui::types::Modifiers;
use quadraui_syntax::{Syntax, SyntaxLanguage};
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

fn undo_kind_error(got: &str) -> Error {
    Error::new(
        Status::InvalidArg,
        format!("undo must be \"linear\" or \"tree\", got {got:?}"),
    )
}

/// Resolves an `undo` string to the [`UndoKind`] it names. `None` (the
/// default, unset) means [`UndoKind::Linear`] —
/// `quadraui::app::EditorWidget::new`'s own default; see that
/// constructor's doc for why.
fn resolve_undo_kind(name: Option<&str>) -> Result<UndoKind> {
    match name {
        None | Some("linear") => Ok(UndoKind::Linear),
        Some("tree") => Ok(UndoKind::Tree),
        Some(other) => Err(undo_kind_error(other)),
    }
}

/// `"linear"`/`"tree"` for whichever [`UndoKind`] names `kind`.
fn undo_kind_name(kind: UndoKind) -> &'static str {
    match kind {
        UndoKind::Linear => "linear",
        UndoKind::Tree => "tree",
    }
}

/// Resolves a `language=` string (an LSP-style id like `"rust"`, or a
/// markdown fence name like `"py"`/`"js"`) to a [`SyntaxLanguage`] this
/// build has a grammar for — `Err` names every language this build
/// actually has compiled in, so an unsupported language is a clear error
/// rather than a silent "no highlighting".
fn resolve_language(name: &str) -> Result<SyntaxLanguage> {
    SyntaxLanguage::from_language_id(name)
        .or_else(|| SyntaxLanguage::from_name(name))
        .ok_or_else(|| language_error(name))
}

fn language_error(got: &str) -> Error {
    let known: Vec<&str> = SyntaxLanguage::ALL
        .iter()
        .map(|l| l.language_id())
        .collect();
    Error::new(
        Status::InvalidArg,
        format!(
            "unknown language {got:?} -- this build has: {}",
            known.join(", ")
        ),
    )
}

/// The [`DocumentId`] `widget`'s session view shows — `None` only if the
/// session/view this [`CodeEditorHandle`] was built with is somehow gone,
/// which never happens through this crate's own constructors.
fn doc_id_of(widget: &EditorWidget) -> Option<DocumentId> {
    Some(widget.session().view(widget.view_id())?.document())
}

/// The document `widget`'s session view shows, mutably — see
/// [`doc_id_of`] for when this is `None`.
fn document_mut(widget: &mut EditorWidget) -> Option<RefMut<'_, Document>> {
    let doc_id = doc_id_of(widget)?;
    RefMut::filter_map(widget.session_mut(), |s| s.document_mut(doc_id)).ok()
}

/// The LSP-style language id (`"rust"`, `"sql"`, …) of whatever
/// [`quadraui_syntax::Syntax`] `widget`'s document currently has
/// attached, or `None` if it has none.
fn language_id_of(widget: &EditorWidget) -> Option<String> {
    let doc_id = doc_id_of(widget)?;
    widget
        .session()
        .document(doc_id)?
        .syntax()
        .map(|syntax| syntax.language_id().to_string())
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
    /// `"vscode"`, defaulting to `"vim"`), with `undo` (`"linear"` or
    /// `"tree"`, defaulting to `"linear"`) as the document's undo
    /// backend — see `quadraui::app::EditorWidget::new_with_undo_kind`'s
    /// own doc for the tradeoff. `language`, if given, attaches
    /// tree-sitter highlighting for it up front — see
    /// [`CodeEditorHandle::set_language`].
    #[napi(constructor)]
    pub fn new(
        text: String,
        keymap: Option<String>,
        language: Option<String>,
        undo: Option<String>,
    ) -> Result<Self> {
        let undo_kind = resolve_undo_kind(undo.as_deref())?;
        let keymap_box: Box<dyn Keymap> = match keymap.as_deref().unwrap_or("vim") {
            "vim" => Box::new(VimKeymap::new(Default::default())),
            "vscode" => Box::new(VsCodeKeymap::new(Default::default())),
            other => return Err(keymap_error(other)),
        };
        let mut widget = EditorWidget::new_with_undo_kind(HANDLE_ID, &text, keymap_box, undo_kind);
        if let Some(language) = language.as_deref() {
            widget = widget.with_language(resolve_language(language)?);
        }
        Ok(Self { widget })
    }

    /// Which undo backend this session's document uses: `"linear"` or
    /// `"tree"` — see [`CodeEditorHandle::new`]'s own `undo` doc.
    #[napi(js_name = "undoKind")]
    pub fn undo_kind(&self) -> Option<String> {
        let doc_id = doc_id_of(&self.widget)?;
        let kind = self.widget.session().document(doc_id)?.undo_kind();
        Some(undo_kind_name(kind).to_string())
    }

    /// The LSP-style id (`"rust"`, `"sql"`, …) of the language currently
    /// highlighted, or `None` if none is attached.
    #[napi]
    pub fn language(&self) -> Option<String> {
        language_id_of(&self.widget)
    }

    /// Attaches tree-sitter highlighting for `language` (an LSP-style id
    /// like `"rust"`, or a markdown fence name like `"py"`/`"js"`) to the
    /// document, replacing whatever was attached before — the same
    /// `quadraui_editor::Document::attach_syntax` sync
    /// `EditorWidget::with_language` uses, so edits, undo/redo and
    /// `setText` keep the highlighting correct afterwards. `None` (an
    /// omitted argument, from JS) detaches highlighting entirely, painting
    /// plain text again — for a host switching to a file with no known
    /// language. A no-op when the document already has a [`Syntax`] for
    /// the same resolved [`SyntaxLanguage`] (comparing resolved languages,
    /// not raw names, so an alias like `"py"` matches a document already
    /// attached via its canonical id `"python"`) — a declarative caller
    /// that re-resolves `language` every render never rebuilds the
    /// highlighter or reparses from scratch. Raises for a language this
    /// build has no grammar compiled in for.
    #[napi(js_name = "setLanguage")]
    pub fn set_language(&mut self, language: Option<String>) -> Result<()> {
        let resolved = language.as_deref().map(resolve_language).transpose()?;
        let Some(mut doc) = document_mut(&mut self.widget) else {
            return Ok(());
        };
        let current = doc.syntax().map(|syntax| syntax.language());
        if current == resolved {
            return Ok(());
        }
        match resolved {
            Some(lang) => doc.attach_syntax(Syntax::new_for_language(lang)),
            None => {
                doc.detach_syntax();
            }
        }
        Ok(())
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

    /// Undoes one step of the document's history, independent of the
    /// active keymap — the same session `u`/`Ctrl-R` (vim) or `Ctrl-Z`
    /// (VS Code) reach through their own keymap grammar, callable
    /// directly for a host's own Edit-menu/toolbar item with no key to
    /// synthesize — see `EditorWidget::undo`. Returns whether there was
    /// anything to undo.
    #[napi]
    pub fn undo(&mut self) -> bool {
        self.widget.undo()
    }

    /// [`CodeEditorHandle::undo`]'s counterpart — see `EditorWidget::redo`.
    #[napi]
    pub fn redo(&mut self) -> bool {
        self.widget.redo()
    }

    /// Replaces every selection with one spanning the whole document —
    /// the "Select All" a host's own Edit menu wants, independent of
    /// either keymap's own grammar — see `EditorWidget::select_all`.
    #[napi(js_name = "selectAll")]
    pub fn select_all(&mut self) {
        self.widget.select_all();
    }

    /// The primary selection's plain text, or `None` for a bare cursor —
    /// for a host's own Copy/Cut menu action to hand to its real system
    /// clipboard (there is no clipboard access through this binding
    /// itself) alongside [`CodeEditorHandle::copy`]/[`CodeEditorHandle::cut`] —
    /// see `EditorWidget::selected_text`.
    #[napi(js_name = "selectedText")]
    pub fn selected_text(&self) -> Option<String> {
        self.widget.selected_text().map(|(text, _)| text)
    }

    /// Marks the primary selection's text copied on the session's own
    /// in-process clipboard, mirroring what a keymap-driven `Ctrl-C`/`y`
    /// would leave there — so a later keymap-driven paste (vim's `p`, VS
    /// Code's `Ctrl-V`) sees it even when the host never calls
    /// `paste()` itself. `False` (a no-op) if the primary selection is a
    /// bare cursor — see `EditorWidget::copy`.
    #[napi]
    pub fn copy(&mut self) -> bool {
        self.widget.copy()
    }

    /// [`CodeEditorHandle::copy`]'s text, then deletes it as one undo
    /// step. `False` (a no-op) under the same condition as `copy()` — see
    /// `EditorWidget::cut`.
    #[napi]
    pub fn cut(&mut self) -> bool {
        self.widget.cut()
    }

    /// Inserts `text` at the primary cursor, replacing the primary
    /// selection first if there is one, as one undo step — the same
    /// shape a `ClipboardPaste` event feeds a focused editor through,
    /// reachable here with no key to synthesize and no register of its
    /// own to read: a host's Edit-menu Paste calls this with whatever its
    /// real system clipboard holds. Returns whether the document's text
    /// actually changed (`false` for empty `text`).
    #[napi]
    pub fn paste(&mut self, text: String) -> bool {
        let before = self.widget.text();
        self.widget.update(EditorInput::paste(text));
        self.widget.text() != before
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

#[cfg(test)]
mod tests {
    use super::*;

    /// `codeEditor.ts`'s `CodeEditor()` re-calls `setLanguage` on every
    /// render with whatever `language` string the caller passes, which
    /// may be a different alias than the one a previous call used for the
    /// same canonical language (e.g. `"py"` then `"python"`, both
    /// `SyntaxLanguage::Python`). `set_language` must resolve both to the
    /// same language and treat the second call as a no-op — not rebuild a
    /// fresh `Syntax` (and reparse the whole document from scratch) every
    /// time. `Syntax::stats().full_parses` only increments on a from-scratch
    /// parse, never on a no-op, so it's the signal this test reads.
    #[test]
    fn set_language_is_idempotent_across_aliases_for_the_same_language() {
        let mut handle = CodeEditorHandle::new("print(1)".to_string(), None, None, None)
            .expect("valid keymap, no language");

        handle
            .set_language(Some("py".to_string()))
            .expect("py is a known alias");
        let full_parses_after_first = {
            let doc = document_mut(&mut handle.widget).expect("doc still open");
            doc.syntax().expect("attach_syntax ran").stats().full_parses
        };
        assert_eq!(
            full_parses_after_first, 1,
            "the first set_language call attaches a fresh Syntax, so exactly one full parse"
        );

        handle
            .set_language(Some("python".to_string()))
            .expect("python is py's canonical id");
        let full_parses_after_second = {
            let doc = document_mut(&mut handle.widget).expect("doc still open");
            doc.syntax()
                .expect("syntax is still attached")
                .stats()
                .full_parses
        };
        assert_eq!(
            full_parses_after_second, full_parses_after_first,
            "a second call naming an equivalent alias for the same resolved language must not \
             reattach (and so must not reparse) the document's Syntax"
        );

        // A call for a genuinely different language still reattaches: a
        // brand new `Syntax` with its own fresh `stats()`, not the `Python`
        // one's stats carried forward.
        handle
            .set_language(Some("sql".to_string()))
            .expect("sql is a known language");
        let (language_after_switch, full_parses_after_switch) = {
            let doc = document_mut(&mut handle.widget).expect("doc still open");
            let syntax = doc.syntax().expect("syntax is still attached");
            (syntax.language(), syntax.stats().full_parses)
        };
        assert_eq!(language_after_switch, SyntaxLanguage::Sql);
        assert_eq!(
            full_parses_after_switch, 1,
            "switching to a different language attaches a fresh Syntax with one full parse"
        );
    }
}
