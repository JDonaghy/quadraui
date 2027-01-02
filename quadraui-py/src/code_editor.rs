//! `quadraui.app`'s `CodeEditor`/`Document`: a thin PyO3 leaf around
//! [`quadraui_binding_core::CodeEditorHandle`], the one shared
//! implementation of the persistent `quadraui::app::EditorWidget`
//! session (the real vim/VS Code keymap engine, undo, and the built-in
//! `:`/`/`/`?` command line) every native binding exposes — see that
//! type's own module doc for the full design (lean change events, the
//! `include_text` escape hatch, how a mouse press/drag/double-click/
//! wheel scroll reaches it). This file only decodes a Python `dict`/PyO3
//! argument into
//! what that type already speaks (`&str`, `serde_json::Value`) and
//! re-encodes its result back into Python; every behaviour lives there,
//! shared with `quadraui-node`'s `CodeEditorHandle`.
//!
//! `python/quadraui/app/code_editor.py`'s `CodeEditor()` builder renders
//! [`CodeEditorHandle::descriptor_json`]'s result as the same `"editor"`
//! wire leaf `python/quadraui/app/nodes.py`'s `Editor()` already builds
//! by hand — painting is unchanged from that builder's own native leaf;
//! only where the descriptor's data comes from differs. Keyboard input,
//! and a mouse press/drag/double-click/wheel scroll, reach
//! [`CodeEditorHandle::handle_event`] the same way `Editor()`'s own doc
//! prescribes for a "typed-in buffer": as the plain top-level event an
//! app's own event handler already receives for a focused, unclaimed key
//! (`KeyPressed`/`CharTyped`), or the `Editor`-addressed pointer/wheel
//! event the app's generic native-leaf routing already resolved against
//! this handle's own node id — `code_editor.py`'s `Document.handle_key`
//! is that recipe, packaged.

use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use quadraui_binding_core::{CodeEditorError, CodeEditorHandle as CoreHandle};

fn code_editor_error(err: CodeEditorError) -> PyErr {
    PyValueError::new_err(err.to_string())
}

fn to_python(py: Python<'_>, value: &impl serde::Serialize) -> PyResult<Py<PyAny>> {
    pythonize::pythonize(py, value)
        .map(|v| v.unbind())
        .map_err(|err| PyValueError::new_err(format!("{err}")))
}

/// `unsendable`: the wrapped [`CoreHandle`] holds a `Box<dyn Keymap>` (and
/// an optional `Box<dyn Fn(..) -> ..>` highlighter), neither `Send`/`Sync`
/// — the same reason `QuiApp` itself (which wraps a `TuiDriver`) is
/// `unsendable`. A `Document` is pinned to the Python thread that created
/// it.
#[pyclass(module = "quadraui", unsendable)]
pub struct CodeEditorHandle {
    inner: CoreHandle,
}

#[pymethods]
impl CodeEditorHandle {
    /// A fresh session on `text`, driven by `keymap` (`"vim"` or
    /// `"vscode"`, defaulting to `"vim"`), with `undo` (`"linear"` or
    /// `"tree"`, defaulting to `"linear"`) as the document's undo
    /// backend. `language`, if given, attaches tree-sitter highlighting
    /// for it up front — see [`Self::set_language`]. `line_numbers`
    /// (default `True`) shows or hides the line-number gutter — see
    /// [`Self::set_line_numbers`].
    #[new]
    #[pyo3(signature = (text, keymap=None, language=None, undo=None, line_numbers=true))]
    fn new(
        text: String,
        keymap: Option<String>,
        language: Option<String>,
        undo: Option<String>,
        line_numbers: bool,
    ) -> PyResult<Self> {
        let inner = CoreHandle::new(
            &text,
            keymap.as_deref(),
            language.as_deref(),
            undo.as_deref(),
            line_numbers,
        )
        .map_err(code_editor_error)?;
        Ok(Self { inner })
    }

    /// A second handle on this handle's own document — a fresh view with
    /// its own cursor, selections, folds, mode, read-only flag and
    /// decorations over the very same buffer, so an edit through either
    /// is visible through the other immediately and both share one undo
    /// history. See `CodeEditorHandle::share_document`.
    fn share_document(&self) -> PyResult<CodeEditorHandle> {
        let inner = self.inner.share_document().map_err(code_editor_error)?;
        Ok(Self { inner })
    }

    /// Whether `other` edits the same document as this handle — see
    /// `CodeEditorHandle::shares_document_with`.
    fn shares_document_with(&self, other: &CodeEditorHandle) -> bool {
        self.inner.shares_document_with(&other.inner)
    }

    /// Whether this handle refuses edits — see [`Self::set_read_only`].
    fn read_only(&self) -> bool {
        self.inner.read_only()
    }

    /// Turns read-only mode on or off: while on, keys, the `:` command
    /// line, `cut`, `paste`, `undo` and `redo` leave the document
    /// unchanged and set the session message to say so; navigation,
    /// selection, search and `copy` keep working, and `set_text` still
    /// replaces the text. Per handle, not per document.
    fn set_read_only(&mut self, read_only: bool) {
        self.inner.set_read_only(read_only);
    }

    /// Which undo backend this session's document uses: `"linear"` or
    /// `"tree"` — see [`Self::new`]'s own `undo=` doc.
    fn undo_kind(&self) -> Option<String> {
        self.inner.undo_kind().map(str::to_string)
    }

    /// The LSP-style id (`"rust"`, `"sql"`, …) of the language currently
    /// highlighted, or `None` if none is attached.
    fn language(&self) -> Option<String> {
        self.inner.language()
    }

    /// Attaches tree-sitter highlighting for `language` (an LSP-style id
    /// like `"rust"`, or a markdown fence name like `"py"`/`"js"`),
    /// replacing whatever was attached before. `None` detaches
    /// highlighting entirely. A no-op when the document already has that
    /// same resolved language attached. Raises `ValueError` for a
    /// language this build has no grammar compiled in for.
    fn set_language(&mut self, language: Option<&str>) -> PyResult<()> {
        self.inner.set_language(language).map_err(code_editor_error)
    }

    /// Whether the line-number gutter is shown.
    fn line_numbers(&self) -> bool {
        self.inner.line_numbers()
    }

    /// Shows or hides the line-number gutter. Takes effect on the next
    /// [`Self::descriptor_json`].
    fn set_line_numbers(&mut self, line_numbers: bool) {
        self.inner.set_line_numbers(line_numbers);
    }

    /// The document's whole text.
    fn text(&self) -> String {
        self.inner.text()
    }

    /// Replaces the whole document's text in one undo step.
    fn set_text(&mut self, text: &str) {
        self.inner.set_text(text);
    }

    /// `{"anchor": {"line", "col"}, "head": {"line", "col"}}` for the
    /// primary selection (a collapsed one is just a cursor, `anchor ==
    /// head`).
    fn selection(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        to_python(py, &self.inner.selection())
    }

    /// The primary cursor's character offset from the start of the
    /// document.
    fn cursor_offset(&self) -> usize {
        self.inner.cursor_offset()
    }

    /// The keymap's current mode label (`"Normal"`, `"Insert"`, `"Command"`
    /// while the built-in `:` line is open, …).
    fn mode_label(&self) -> String {
        self.inner.mode_label()
    }

    /// The active keymap's name: `"vim"` or `"vscode"`.
    fn keymap_name(&self) -> String {
        self.inner.keymap_name()
    }

    /// Swaps the active keymap, keeping selections — `"vim"` or
    /// `"vscode"`.
    fn set_keymap(&mut self, keymap: &str) -> PyResult<()> {
        self.inner.set_keymap(keymap).map_err(code_editor_error)
    }

    /// Which prompt is open right now, if any: `"command"` for the
    /// built-in `:` line, `"search_forward"`/`"search_backward"` for
    /// `/`/`?`, or `None` when none is open.
    fn prompt_kind(&self) -> Option<&'static str> {
        self.inner.prompt_kind()
    }

    /// The text typed into the open prompt so far, without its leading
    /// `:`/`/`/`?` glyph — `None` when no prompt is open.
    fn prompt_input(&self) -> Option<String> {
        self.inner.prompt_input()
    }

    /// The open prompt's own cursor, as a byte offset into
    /// [`Self::prompt_input`] — `None` when no prompt is open.
    fn prompt_cursor(&self) -> Option<usize> {
        self.inner.prompt_cursor()
    }

    /// Opens the built-in search prompt with no key to synthesize —
    /// `forward=True` for `/`, `False` for `?` — for a host's own Find/
    /// Find Previous menu item or toolbar button.
    fn open_search(&mut self, forward: bool) {
        self.inner.open_search(forward);
    }

    /// Closes whichever prompt is open without acting on it, the same as
    /// the user pressing Escape while typing one — for a host's own
    /// Cancel affordance with no key to synthesize.
    fn cancel_prompt(&mut self) {
        self.inner.cancel_prompt();
    }

    /// Informs the session of the real rendered viewport size, in cells.
    /// Optional: scroll-to-cursor behaves reasonably without it (a
    /// 200-line floor keeps [`Self::descriptor_json`] painting a full
    /// first frame), this just sharpens it once the host knows its own
    /// layout.
    fn set_viewport_size(&mut self, rows: usize, cols: usize) {
        self.inner.set_viewport_size(rows, cols);
    }

    /// Whether the view wraps long lines at the viewport edge instead of
    /// scrolling horizontally.
    fn wrap(&self) -> bool {
        self.inner.wrap()
    }

    /// Turns line wrap on or off. Takes effect on the next
    /// [`Self::descriptor_json`].
    fn set_wrap(&mut self, wrap: bool) {
        self.inner.set_wrap(wrap);
    }

    /// Records `start..=end` as a fold region without opening or closing
    /// it — see `quadraui_editor::View::define_fold`.
    fn define_fold(&mut self, start: usize, end: usize) {
        self.inner.define_fold(start, end);
    }

    /// Closes the fold `start..=end`, hiding `start+1..=end` under the
    /// always-visible header `start`.
    fn close_fold(&mut self, start: usize, end: usize) {
        self.inner.close_fold(start, end);
    }

    /// Opens (reveals) the fold whose header is `start`, keeping its
    /// definition for a later reclose.
    fn open_fold(&mut self, start: usize) {
        self.inner.open_fold(start);
    }

    /// Opens every fold in the view, keeping every definition.
    fn open_all_folds(&mut self) {
        self.inner.open_all_folds();
    }

    /// `{"start", "end"}` for the closed fold whose header is `line`, or
    /// `None`.
    fn fold_at(&self, py: Python<'_>, line: usize) -> PyResult<Py<PyAny>> {
        to_python(py, &self.inner.fold_at(line))
    }

    /// Toggles the fold at `line`, like vim's `za`: opens the closed
    /// fold around `line` if there is one; otherwise closes the
    /// innermost fold already defined there, or — when nothing is
    /// defined yet — an indent-derived range. Returns whether the
    /// view's fold state changed.
    fn toggle_fold(&mut self, line: usize) -> bool {
        self.inner.toggle_fold(line)
    }

    /// The column width the per-line indent guides in
    /// [`Self::descriptor_json`] draw a rule at every multiple of — `0`
    /// (the default) draws none.
    fn indent_width(&self) -> usize {
        self.inner.indent_width()
    }

    /// Sets [`Self::indent_width`]. Takes effect on the next
    /// [`Self::descriptor_json`].
    fn set_indent_width(&mut self, indent_width: usize) {
        self.inner.set_indent_width(indent_width);
    }

    /// Adds a diagnostic over the buffer span `start_line:start_col` ..
    /// `end_line:end_col`, painted through [`Self::descriptor_json`]'s
    /// per-line `diagnostics`/`diagnostic_gutter`, and shifted (or
    /// dropped) with later edits. `severity` is one of `"error"`/
    /// `"warning"`/`"information"`/`"hint"` (LSP's own four, worst
    /// first). Raises `ValueError` for any other string. Returns the id a
    /// later [`Self::remove_diagnostic`] takes it back out with.
    fn set_diagnostic(
        &mut self,
        start_line: usize,
        start_col: usize,
        end_line: usize,
        end_col: usize,
        severity: &str,
        message: String,
    ) -> PyResult<u64> {
        self.inner
            .set_diagnostic(
                ((start_line, start_col), (end_line, end_col)),
                severity,
                message,
            )
            .map_err(code_editor_error)
    }

    /// Removes the diagnostic [`Self::set_diagnostic`] returned `id` for.
    /// Returns whether it was still there to remove.
    fn remove_diagnostic(&mut self, id: u64) -> bool {
        self.inner.remove_diagnostic(id)
    }

    /// Drops every diagnostic at once.
    fn clear_diagnostics(&mut self) {
        self.inner.clear_diagnostics();
    }

    /// Every diagnostic currently anchored to the document, in no
    /// particular order: `[{"id", "start", "end", "severity", "message"}]`.
    fn diagnostics(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        to_python(py, &self.inner.diagnostics())
    }

    /// Sets `line`'s inline annotation (virtual text shown after its
    /// content — git blame, a plugin's own commentary, …), replacing
    /// whatever annotation was on that line before — painted through
    /// [`Self::descriptor_json`]'s per-line `annotation_runs`. Returns
    /// the id a later [`Self::remove_annotation`] takes it back out with.
    fn set_annotation(&mut self, line: usize, text: String) -> u64 {
        self.inner.set_annotation(line, text)
    }

    /// Removes the annotation [`Self::set_annotation`] returned `id` for.
    /// Returns whether it was still there to remove.
    fn remove_annotation(&mut self, id: u64) -> bool {
        self.inner.remove_annotation(id)
    }

    /// Drops every annotation at once.
    fn clear_annotations(&mut self) {
        self.inner.clear_annotations();
    }

    /// Every annotation currently anchored to the document, in no
    /// particular order: `[{"id", "line", "text"}]`.
    fn annotations(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        to_python(py, &self.inner.annotations())
    }

    /// `{"open": {"line", "col"}, "close": {"line", "col"}}` for the
    /// `()`/`[]`/`{}` pair the primary cursor sits on right now, or
    /// `None` if it isn't on one, or that one has no match in the
    /// buffer. Buffer positions, independent of which rows are currently
    /// scrolled into view — unlike [`Self::descriptor_json`]'s own
    /// `bracket_match_positions`, which is already mapped onto (and
    /// dropped when either side scrolls past) the visible viewport.
    fn bracket_match(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        to_python(py, &self.inner.bracket_match())
    }

    /// Undoes one step of the document's history, independent of the
    /// active keymap — the same session `u`/`Ctrl-R` (vim) or `Ctrl-Z`
    /// (VS Code) reach through their own keymap grammar, callable
    /// directly for a host's own Edit-menu/toolbar item with no key to
    /// synthesize — see `EditorWidget::undo`. Returns whether there was
    /// anything to undo.
    fn undo(&mut self) -> bool {
        self.inner.undo()
    }

    /// [`CodeEditorHandle::undo`]'s counterpart — see `EditorWidget::redo`.
    fn redo(&mut self) -> bool {
        self.inner.redo()
    }

    /// Replaces every selection with one spanning the whole document —
    /// the "Select All" a host's own Edit menu wants, independent of
    /// either keymap's own grammar — see `EditorWidget::select_all`.
    fn select_all(&mut self) {
        self.inner.select_all();
    }

    /// The primary selection's plain text, or `None` for a bare cursor —
    /// for a host's own Copy/Cut menu action to hand to its real system
    /// clipboard (there is no clipboard access through this binding
    /// itself) alongside [`CodeEditorHandle::copy`]/[`CodeEditorHandle::cut`] —
    /// see `EditorWidget::selected_text`.
    fn selected_text(&self) -> Option<String> {
        self.inner.selected_text()
    }

    /// Marks the primary selection's text copied on the session's own
    /// in-process clipboard, mirroring what a keymap-driven `Ctrl-C`/`y`
    /// would leave there — so a later keymap-driven paste (vim's `p`, VS
    /// Code's `Ctrl-V`) sees it even when the host never calls
    /// `paste()` itself. `False` (a no-op) if the primary selection is a
    /// bare cursor — see `EditorWidget::copy`.
    fn copy(&mut self) -> bool {
        self.inner.copy()
    }

    /// [`CodeEditorHandle::copy`]'s text, then deletes it as one undo
    /// step. `False` (a no-op) under the same condition as `copy()` — see
    /// `EditorWidget::cut`.
    fn cut(&mut self) -> bool {
        self.inner.cut()
    }

    /// Inserts `text` at the primary cursor, replacing the primary
    /// selection first if there is one, as one undo step — the same
    /// shape a `ClipboardPaste` event feeds a focused editor through,
    /// reachable here with no key to synthesize and no register of its
    /// own to read: a host's Edit-menu Paste calls this with whatever its
    /// real system clipboard holds. Returns whether the document's text
    /// actually changed (`False` for empty `text`).
    fn paste(&mut self, text: String) -> bool {
        self.inner.paste(text)
    }

    /// Replaces the half-open character range `start..end` — the same
    /// offset convention as [`Self::cursor_offset`] — with `text`, as one
    /// undo step, leaving the cursor just after it. For a completion
    /// popup's "accept" action: replace the typed prefix
    /// [`Self::word_at_cursor`] found with the chosen item's full text,
    /// in place of synthesizing one Backspace key event per prefix
    /// character and a separate [`Self::paste`]. `start`/`end` are
    /// clamped to the document's length and swapped if `start > end`,
    /// rather than raising — see `EditorWidget::replace_range`'s own doc
    /// for why. Returns whether the document's text actually changed.
    fn replace_range(&mut self, start: usize, end: usize, text: &str) -> bool {
        self.inner.replace_range(start, end, text)
    }

    /// `{"prefix", "start"}`: the identifier run (alphanumeric or `_`)
    /// immediately before the primary cursor, and the character offset
    /// — [`Self::cursor_offset`]'s own convention, ready for
    /// [`Self::replace_range`]'s own `start` — where it begins.
    /// `{"prefix": "", "start": }` the cursor's own offset when the
    /// cursor has no such character right before it.
    fn word_at_cursor(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        to_python(py, &self.inner.word_at_cursor())
    }

    /// The `quadraui::primitives::editor::Editor` descriptor for the
    /// session's current state. The caller (`code_editor.py`) overwrites
    /// `id` with the real wire node id before handing it to the renderer.
    fn descriptor_json(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        to_python(py, &self.inner.descriptor_json())
    }

    /// Feeds one app-level event (as an app's own event handler, or the
    /// test harness, already shapes it — a dict mirroring `UiEvent`'s own
    /// tagged representation) into the session — a no-op reporting
    /// `consumed: False` for an event this session has nothing to do
    /// with. Consumes a `KeyPressed`/`CharTyped`, and a pointer press,
    /// drag, double-click or wheel scroll already resolved into an
    /// `Editor`-tagged event (the generic native-leaf pointer routing
    /// every app already runs for the `"editor"` wire leaf
    /// `descriptor_json` renders) — this never checks that event's own
    /// literal target id against anything (this handle has no real node
    /// id of its own to compare against), so a caller with more than one
    /// `CodeEditor` on screen has to pick which one's `handle_event` an
    /// event reaches itself, exactly like it already must for a
    /// `KeyPressed`, which carries no target at all; `code_editor.py`'s
    /// own `Document.handle_key` doc has the recipe. `include_text`
    /// (default `True`, for a caller that
    /// hasn't moved off the old whole-document payload) fetches the
    /// document's full text into the result's `text` field; `False`
    /// never does, not even on a real edit — see
    /// `quadraui_binding_core::code_editor`'s own module doc for why
    /// that's the shape a caller handling a very large document should
    /// use. Either way, `edits`/`version` are always populated:
    ///
    /// ```text
    /// {
    ///   "consumed": bool,
    ///   "version": int,
    ///   "edits": [{"op": "insert", "pos": {"line","col"}, "text": str}
    ///             | {"op": "delete", "start": {"line","col"}, "end": {"line","col"}}],
    ///   "edits_complete": bool,  # False: "edits" is missing its oldest entries -- re-fetch text() instead
    ///   "text_changed": bool, "text": str | None,   # only present if include_text
    ///   "selection_changed": bool, "selection": Selection,
    ///   "mode_changed": bool, "mode": str,
    ///   "commands": [{"name", "args"}],
    ///   "host_commands": [{"name", "args"}],
    ///   "message": str | None,
    /// }
    /// ```
    #[pyo3(signature = (event, include_text=true))]
    fn handle_event(
        &mut self,
        py: Python<'_>,
        event: &Bound<'_, PyAny>,
        include_text: bool,
    ) -> PyResult<Py<PyAny>> {
        let event_value: serde_json::Value =
            pythonize::depythonize(event).unwrap_or(serde_json::Value::Null);
        let result = self.inner.handle_event(&event_value, include_text);
        to_python(py, &result)
    }
}
