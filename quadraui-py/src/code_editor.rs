//! `quadraui.app`'s `CodeEditor`/`Document`: a persistent
//! `quadraui::app::EditorWidget` session (the real vim/VS Code keymap
//! engine, undo, and the built-in `:`/`/`/`?` command line — see that
//! type's own module doc) exposed as a standalone PyO3 class.
//!
//! Unlike every other class in this crate, [`CodeEditorHandle`] has no
//! dependency on `QuiApp`'s own `TuiDriver`/`PyAppLogic` machinery: a
//! `Document`'s real state is this widget, not anything on the headless
//! render pipeline. `python/quadraui/app/code_editor.py`'s `CodeEditor()`
//! builder renders [`CodeEditorHandle::descriptor_json`]'s result as the
//! same `"editor"` wire leaf `python/quadraui/app/nodes.py`'s `Editor()`
//! already builds by hand (same `quadraui::primitives::editor::Editor`
//! fields, serialized straight off that real struct instead of
//! hand-assembled) — painting is unchanged from that builder's own native
//! leaf; only where the descriptor's data comes from differs. Keyboard
//! input reaches [`CodeEditorHandle::handle_event`] the same way
//! `Editor()`'s own doc prescribes for a "typed-in buffer": as the plain
//! top-level `KeyPressed`/`CharTyped` event an app's own event handler
//! already receives for a focused, unclaimed key — `code_editor.py`'s
//! `Document.handle_key` is that recipe, packaged.
//!
//! **Pointer/scroll input is deliberately out of scope here** — see
//! `quadraui-node/src/code_editor.rs`'s matching doc comment; the
//! reasoning (`EditorInput`'s `Place`/`SelectWord`/`Scroll` variants have
//! no public constructor outside `quadraui::app::editor`'s own private
//! dispatch) is identical for this binding.

use std::cell::RefMut;

use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use serde_json::json;

use quadraui::app::quadraui_editor::{
    Document, DocumentId, Keymap, UndoKind, VimKeymap, VsCodeKeymap,
};
use quadraui::app::{EditorInput, EditorWidget};
use quadraui::event::{Key, Rect, UiEvent};
use quadraui::types::Modifiers;
use quadraui_syntax::{Syntax, SyntaxLanguage};
use quadraui_text::Effect;

/// The fixed internal `quadraui::types::WidgetId` every [`CodeEditorHandle`]
/// is addressed by. Never seen by Python: `code_editor.py`'s `CodeEditor()`
/// overwrites `descriptor_json()`'s own `id` field with the real wire node
/// id on every render, the same way `Editor()` does for its hand-built
/// payload.
const HANDLE_ID: &str = "code-editor";

fn keymap_error(got: &str) -> PyErr {
    PyValueError::new_err(format!("keymap must be \"vim\" or \"vscode\", got {got:?}"))
}

fn undo_kind_error(got: &str) -> PyErr {
    PyValueError::new_err(format!("undo must be \"linear\" or \"tree\", got {got:?}"))
}

/// Resolves an `undo=` string to the [`UndoKind`] it names. `None`
/// (the default, unset) means [`UndoKind::Linear`] —
/// `quadraui::app::EditorWidget::new`'s own default; see that
/// constructor's doc for why.
fn resolve_undo_kind(name: Option<&str>) -> PyResult<UndoKind> {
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
fn resolve_language(name: &str) -> PyResult<SyntaxLanguage> {
    SyntaxLanguage::from_language_id(name)
        .or_else(|| SyntaxLanguage::from_name(name))
        .ok_or_else(|| language_error(name))
}

fn language_error(got: &str) -> PyErr {
    let known: Vec<&str> = SyntaxLanguage::ALL
        .iter()
        .map(|l| l.language_id())
        .collect();
    PyValueError::new_err(format!(
        "unknown language {got:?} -- this build has: {}",
        known.join(", ")
    ))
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
/// `KeyPressed`/`CharTyped` event (a pointer/scroll/focus/etc. event
/// `handle_event` has nothing to do with; see this module's own doc).
fn key_input_for(event: &Bound<'_, PyAny>) -> Option<(Key, Modifiers)> {
    let ui: UiEvent = pythonize::depythonize(event).ok()?;
    match ui {
        UiEvent::KeyPressed { key, modifiers, .. } => Some((key, modifiers)),
        UiEvent::CharTyped(c) => Some((Key::Char(c), Modifiers::default())),
        _ => None,
    }
}

fn selection_json(widget: &EditorWidget) -> serde_json::Value {
    let Some(selections) = widget.selections() else {
        return serde_json::Value::Null;
    };
    let primary = selections.primary();
    json!({
        "anchor": { "line": primary.anchor.line, "col": primary.anchor.col },
        "head": { "line": primary.head.line, "col": primary.head.col },
    })
}

fn host_command_json(name: String, args: Vec<String>) -> serde_json::Value {
    json!({ "name": name, "args": args })
}

/// `unsendable`: `EditorWidget` holds a `Box<dyn Keymap>` (and an optional
/// `Box<dyn Fn(..) -> ..>` highlighter), neither `Send`/`Sync` — the same
/// reason `QuiApp` itself (which wraps a `TuiDriver`) is `unsendable`. A
/// `Document` is pinned to the Python thread that created it.
#[pyclass(module = "quadraui", unsendable)]
pub struct CodeEditorHandle {
    widget: EditorWidget,
}

#[pymethods]
impl CodeEditorHandle {
    /// A fresh session on `text`, driven by `keymap` (`"vim"` or
    /// `"vscode"`, defaulting to `"vim"`), with `undo` (`"linear"` or
    /// `"tree"`, defaulting to `"linear"`) as the document's undo
    /// backend — see `quadraui::app::EditorWidget::new_with_undo_kind`'s
    /// own doc for the tradeoff. `language`, if given, attaches
    /// tree-sitter highlighting for it up front — see
    /// [`CodeEditorHandle::set_language`]. `line_numbers` (default `True`)
    /// shows or hides the line-number gutter — see
    /// [`CodeEditorHandle::set_line_numbers`].
    #[new]
    #[pyo3(signature = (text, keymap=None, language=None, undo=None, line_numbers=true))]
    fn new(
        text: String,
        keymap: Option<String>,
        language: Option<String>,
        undo: Option<String>,
        line_numbers: bool,
    ) -> PyResult<Self> {
        let undo_kind = resolve_undo_kind(undo.as_deref())?;
        let keymap_box: Box<dyn Keymap> = match keymap.as_deref().unwrap_or("vim") {
            "vim" => Box::new(VimKeymap::new(Default::default())),
            "vscode" => Box::new(VsCodeKeymap::new(Default::default())),
            other => return Err(keymap_error(other)),
        };
        let mut widget = EditorWidget::new_with_undo_kind(HANDLE_ID, &text, keymap_box, undo_kind)
            .with_line_numbers(line_numbers);
        if let Some(language) = language.as_deref() {
            widget = widget.with_language(resolve_language(language)?);
        }
        Ok(Self { widget })
    }

    /// Which undo backend this session's document uses: `"linear"` or
    /// `"tree"` — see [`CodeEditorHandle::new`]'s own `undo=` doc.
    fn undo_kind(&self) -> Option<String> {
        let doc_id = doc_id_of(&self.widget)?;
        let kind = self.widget.session().document(doc_id)?.undo_kind();
        Some(undo_kind_name(kind).to_string())
    }

    /// The LSP-style id (`"rust"`, `"sql"`, …) of the language currently
    /// highlighted, or `None` if none is attached.
    fn language(&self) -> Option<String> {
        language_id_of(&self.widget)
    }

    /// Attaches tree-sitter highlighting for `language` (an LSP-style id
    /// like `"rust"`, or a markdown fence name like `"py"`/`"js"`) to the
    /// document, replacing whatever was attached before — the same
    /// `quadraui_editor::Document::attach_syntax` sync
    /// `EditorWidget::with_language` uses, so edits, undo/redo and
    /// `set_text` keep the highlighting correct afterwards. `None`
    /// detaches highlighting entirely, painting plain text again — for a
    /// host switching to a file with no known language. A no-op when the
    /// document already has a [`Syntax`] for the same resolved
    /// [`SyntaxLanguage`] (comparing resolved languages, not raw names, so
    /// an alias like `"py"` matches a document already attached via its
    /// canonical id `"python"`) — a declarative caller that re-resolves
    /// `language=` every render never rebuilds the highlighter or
    /// reparses from scratch. Raises `ValueError` for a language this
    /// build has no grammar compiled in for.
    fn set_language(&mut self, language: Option<&str>) -> PyResult<()> {
        let resolved = language.map(resolve_language).transpose()?;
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

    /// Whether the line-number gutter is shown.
    fn line_numbers(&self) -> bool {
        self.widget.line_numbers()
    }

    /// Shows or hides the line-number gutter — see
    /// `EditorWidget::set_line_numbers`. Takes effect on the next
    /// [`CodeEditorHandle::descriptor_json`].
    fn set_line_numbers(&mut self, line_numbers: bool) {
        self.widget.set_line_numbers(line_numbers);
    }

    /// The document's whole text.
    fn text(&self) -> String {
        self.widget.text()
    }

    /// Replaces the whole document's text in one undo step — see
    /// `EditorWidget::set_text`.
    fn set_text(&mut self, text: &str) {
        self.widget.set_text(text);
    }

    /// `{"anchor": {"line", "col"}, "head": {"line", "col"}}` for the
    /// primary selection (a collapsed one is just a cursor, `anchor ==
    /// head`).
    fn selection(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        pythonize::pythonize(py, &selection_json(&self.widget))
            .map(|v| v.unbind())
            .map_err(|err| PyValueError::new_err(format!("selection: {err}")))
    }

    /// The primary cursor's character offset from the start of the
    /// document — see `EditorWidget::cursor_offset`.
    fn cursor_offset(&self) -> usize {
        self.widget.cursor_offset()
    }

    /// The keymap's current mode label (`"Normal"`, `"Insert"`, `"Command"`
    /// while the built-in `:` line is open, …) — see
    /// `EditorWidget::mode_label`.
    fn mode_label(&self) -> String {
        self.widget.mode_label().to_string()
    }

    /// The active keymap's name: `"vim"` or `"vscode"`.
    fn keymap_name(&self) -> String {
        self.widget.keymap_name().to_string()
    }

    /// Swaps the active keymap, keeping selections — `"vim"` or
    /// `"vscode"`. A no-op (`EditorWidget::set_keymap` is called
    /// regardless) when `keymap` already names the active one.
    fn set_keymap(&mut self, keymap: &str) -> PyResult<()> {
        match keymap {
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
    /// `descriptor_json` painting a full first frame), this just sharpens
    /// it once the host knows its own layout.
    fn set_viewport_size(&mut self, rows: usize, cols: usize) {
        self.widget.set_viewport_size(rows, cols);
    }

    /// Undoes one step of the document's history, independent of the
    /// active keymap — the same session `u`/`Ctrl-R` (vim) or `Ctrl-Z`
    /// (VS Code) reach through their own keymap grammar, callable
    /// directly for a host's own Edit-menu/toolbar item with no key to
    /// synthesize — see `EditorWidget::undo`. Returns whether there was
    /// anything to undo.
    fn undo(&mut self) -> bool {
        self.widget.undo()
    }

    /// [`CodeEditorHandle::undo`]'s counterpart — see `EditorWidget::redo`.
    fn redo(&mut self) -> bool {
        self.widget.redo()
    }

    /// Replaces every selection with one spanning the whole document —
    /// the "Select All" a host's own Edit menu wants, independent of
    /// either keymap's own grammar — see `EditorWidget::select_all`.
    fn select_all(&mut self) {
        self.widget.select_all();
    }

    /// The primary selection's plain text, or `None` for a bare cursor —
    /// for a host's own Copy/Cut menu action to hand to its real system
    /// clipboard (there is no clipboard access through this binding
    /// itself) alongside [`CodeEditorHandle::copy`]/[`CodeEditorHandle::cut`] —
    /// see `EditorWidget::selected_text`.
    fn selected_text(&self) -> Option<String> {
        self.widget.selected_text().map(|(text, _)| text)
    }

    /// Marks the primary selection's text copied on the session's own
    /// in-process clipboard, mirroring what a keymap-driven `Ctrl-C`/`y`
    /// would leave there — so a later keymap-driven paste (vim's `p`, VS
    /// Code's `Ctrl-V`) sees it even when the host never calls
    /// `paste()` itself. `False` (a no-op) if the primary selection is a
    /// bare cursor — see `EditorWidget::copy`.
    fn copy(&mut self) -> bool {
        self.widget.copy()
    }

    /// [`CodeEditorHandle::copy`]'s text, then deletes it as one undo
    /// step. `False` (a no-op) under the same condition as `copy()` — see
    /// `EditorWidget::cut`.
    fn cut(&mut self) -> bool {
        self.widget.cut()
    }

    /// Inserts `text` at the primary cursor, replacing the primary
    /// selection first if there is one, as one undo step — the same
    /// shape a `ClipboardPaste` event feeds a focused editor through,
    /// reachable here with no key to synthesize and no register of its
    /// own to read: a host's Edit-menu Paste calls this with whatever its
    /// real system clipboard holds. Returns whether the document's text
    /// actually changed (`False` for empty `text`).
    fn paste(&mut self, text: String) -> bool {
        let before = self.widget.text();
        self.widget.update(EditorInput::paste(text));
        self.widget.text() != before
    }

    /// The `quadraui::primitives::editor::Editor` descriptor for the
    /// session's current state, serialized straight off that struct — the
    /// same fields `Editor()` (`python/quadraui/app/nodes.py`)
    /// hand-assembles into its own `editor` wire payload. The caller
    /// (`code_editor.py`) overwrites `id` with the real wire node id
    /// before handing it to the renderer.
    fn descriptor_json(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let descriptor = self.widget.descriptor(Rect::default());
        let value = serde_json::to_value(descriptor)
            .map_err(|err| PyValueError::new_err(format!("descriptor_json: {err}")))?;
        pythonize::pythonize(py, &value)
            .map(|v| v.unbind())
            .map_err(|err| PyValueError::new_err(format!("descriptor_json: {err}")))
    }

    /// Feeds one app-level event (as an app's own event handler, or the
    /// test harness, already shapes it — a dict mirroring `UiEvent`'s own
    /// tagged representation) into the session — a no-op reporting
    /// `consumed: False` for anything other than a `KeyPressed`/
    /// `CharTyped`. Diffs the session's text/selection/mode before and
    /// after so the caller can fire exactly the semantic events that
    /// actually changed:
    ///
    /// ```text
    /// {
    ///   "consumed": bool,
    ///   "text_changed": bool, "text": str,
    ///   "selection_changed": bool, "selection": Selection,
    ///   "mode_changed": bool, "mode": str,
    ///   "commands": [{"name", "args"}],      # a submitted ":" line's own
    ///                                        # unhandled Effect::HostCommand —
    ///                                        # the "command" event (e.g. ":w")
    ///   "host_commands": [{"name", "args"}], # HostCommand routed straight
    ///                                        # to EditorHost::unknown_command,
    ///                                        # bypassing the command line —
    ///                                        # the "host_command" event
    ///   "message": str | None,
    /// }
    /// ```
    fn handle_event(&mut self, py: Python<'_>, event: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
        let Some((key, mods)) = key_input_for(event) else {
            return pythonize::pythonize(py, &json!({ "consumed": false }))
                .map(|v| v.unbind())
                .map_err(|err| PyValueError::new_err(format!("handle_event: {err}")));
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
        let host_commands: Vec<serde_json::Value> = host_commands
            .into_iter()
            .map(|(name, args)| host_command_json(name, args))
            .collect();

        let text_after = self.widget.text();
        let mode_after = self.widget.mode_label().to_string();
        let selection_after = selection_json(&self.widget);

        let result = json!({
            "consumed": true,
            "text_changed": text_after != text_before,
            "text": text_after,
            "selection_changed": selection_after != selection_before,
            "selection": selection_after,
            "mode_changed": mode_after != mode_before,
            "mode": mode_after,
            "commands": commands,
            "host_commands": host_commands,
            "message": self.widget.message(),
        });
        pythonize::pythonize(py, &result)
            .map(|v| v.unbind())
            .map_err(|err| PyValueError::new_err(format!("handle_event: {err}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `code_editor.py`'s `CodeEditor()` re-calls `set_language` on every
    /// render with whatever `language=` string the caller passes, which
    /// may be a different alias than the one a previous call used for the
    /// same canonical language (e.g. `"py"` then `"python"`, both
    /// `SyntaxLanguage::Python`). `set_language` must resolve both to the
    /// same language and treat the second call as a no-op — not rebuild a
    /// fresh `Syntax` (and reparse the whole document from scratch) every
    /// time. `Syntax::stats().full_parses` only increments on a from-scratch
    /// parse, never on a no-op, so it's the signal this test reads.
    #[test]
    fn set_language_is_idempotent_across_aliases_for_the_same_language() {
        let mut handle = CodeEditorHandle::new("print(1)".to_string(), None, None, None, true)
            .expect("valid keymap, no language");

        handle
            .set_language(Some("py"))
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
            .set_language(Some("python"))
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
            .set_language(Some("sql"))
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

    #[test]
    fn line_numbers_kwarg_and_setter_drive_the_descriptor_gutter() {
        let mut handle =
            CodeEditorHandle::new("one\ntwo".to_string(), None, None, None, false).expect("valid");
        assert!(!handle.line_numbers());
        let hidden = handle.widget.descriptor(Rect::default());
        assert_eq!(hidden.gutter_char_width, 0);
        assert!(hidden.lines.iter().all(|l| l.gutter_text.is_empty()));

        handle.set_line_numbers(true);
        assert!(handle.line_numbers());
        let shown = handle.widget.descriptor(Rect::default());
        assert_eq!(shown.gutter_char_width, 2);
        assert_eq!(shown.lines[1].gutter_text, "2");
    }
}
