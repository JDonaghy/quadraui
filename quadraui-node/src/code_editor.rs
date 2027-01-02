//! `@quadraui/node/app`'s `CodeEditor`/`Document`: a thin napi-rs leaf
//! around [`quadraui_binding_core::CodeEditorHandle`], the one shared
//! implementation of the persistent `quadraui::app::EditorWidget`
//! session (the real vim/VS Code keymap engine, undo, and the built-in
//! `:`/`/`/`?` command line) every native binding exposes — see that
//! type's own module doc for the full design (lean change events, the
//! `includeText` escape hatch, how a mouse press/drag/double-click/wheel
//! scroll reaches it). This file only decodes a JS value into what that
//! type already speaks (`&str`, `serde_json::Value`) and re-encodes its
//! result back into JS (renaming its snake_case fields to camelCase,
//! this binding's own convention); every behaviour lives there, shared
//! with `quadraui-py`'s `CodeEditorHandle`.
//!
//! `js/app/codeEditor.ts`'s `CodeEditor()` builder renders
//! [`CodeEditorHandle::descriptor_json`]'s result as the same `"editor"`
//! wire leaf `js/app/nodes.ts`'s `Editor()` already builds by hand —
//! painting is unchanged from that builder's own native leaf; only where
//! the descriptor's data comes from differs. Keyboard input, and a mouse
//! press/drag/double-click/wheel scroll, reach
//! [`CodeEditorHandle::handle_event`] the same way `Editor()`'s own doc
//! prescribes for a "typed-in buffer": as the plain top-level event
//! `AppOptions.onEvent` already delivers for a focused, unclaimed key
//! (`KeyPressed`/`CharTyped`), or the `Editor`-tagged pointer/wheel event
//! the app's generic native-leaf routing already resolved — `codeEditor.ts`'s
//! `Document.handleKey` is that recipe, packaged.

use napi::bindgen_prelude::*;
use napi_derive::napi;
use quadraui_binding_core::{CodeEditorError, CodeEditorHandle as CoreHandle, HandleEventResult};
use serde_json::json;

fn code_editor_error(err: CodeEditorError) -> Error {
    Error::new(Status::InvalidArg, err.to_string())
}

/// [`HandleEventResult`] on the wire, JS-side: the same fields, renamed
/// to this binding's own camelCase convention. `text`, when absent
/// (`include_text: false`), comes through as an explicit `null` rather
/// than an omitted key — `serde_json::json!` has no `skip_serializing_if`
/// to lean on here the way `pythonize` does for the Python binding's
/// snake_case shape, and an explicit `null` is the idiomatic TypeScript
/// shape for an optional property anyway.
fn camel_case_result(result: HandleEventResult) -> serde_json::Value {
    json!({
        "consumed": result.consumed,
        "version": result.version,
        "edits": result.edits,
        "editsComplete": result.edits_complete,
        "textChanged": result.text_changed,
        "text": result.text,
        "selectionChanged": result.selection_changed,
        "selection": result.selection,
        "modeChanged": result.mode_changed,
        "mode": result.mode,
        "commands": result.commands,
        "hostCommands": result.host_commands,
        "message": result.message,
    })
}

#[napi]
pub struct CodeEditorHandle {
    inner: CoreHandle,
}

#[napi]
impl CodeEditorHandle {
    /// A fresh session on `text`, driven by `keymap` (`"vim"` or
    /// `"vscode"`, defaulting to `"vim"`), with `undo` (`"linear"` or
    /// `"tree"`, defaulting to `"linear"`) as the document's undo
    /// backend. `language`, if given, attaches tree-sitter highlighting
    /// for it up front — see [`Self::set_language`]. `lineNumbers`
    /// (default `true`) shows or hides the line-number gutter — see
    /// [`Self::set_line_numbers`].
    #[napi(constructor)]
    pub fn new(
        text: String,
        keymap: Option<String>,
        language: Option<String>,
        undo: Option<String>,
        line_numbers: Option<bool>,
    ) -> Result<Self> {
        let inner = CoreHandle::new(
            &text,
            keymap.as_deref(),
            language.as_deref(),
            undo.as_deref(),
            line_numbers.unwrap_or(true),
        )
        .map_err(code_editor_error)?;
        Ok(Self { inner })
    }

    /// A second handle on this handle's own document — a fresh view with
    /// its own cursor, selections, folds, mode, read-only flag and
    /// decorations over the very same buffer, so an edit through either
    /// is visible through the other immediately and both share one undo
    /// history. See `CodeEditorHandle::share_document`.
    #[napi(js_name = "shareDocument")]
    pub fn share_document(&self) -> Result<CodeEditorHandle> {
        let inner = self.inner.share_document().map_err(code_editor_error)?;
        Ok(Self { inner })
    }

    /// Whether `other` edits the same document as this handle — see
    /// `CodeEditorHandle::shares_document_with`.
    #[napi(js_name = "sharesDocumentWith")]
    pub fn shares_document_with(&self, other: &CodeEditorHandle) -> bool {
        self.inner.shares_document_with(&other.inner)
    }

    /// Whether this handle refuses edits — see [`Self::set_read_only`].
    #[napi(js_name = "readOnly")]
    pub fn read_only(&self) -> bool {
        self.inner.read_only()
    }

    /// Turns read-only mode on or off: while on, keys, the `:` command
    /// line, `cut`, `paste`, `undo` and `redo` leave the document
    /// unchanged and set the session message to say so; navigation,
    /// selection, search and `copy` keep working, and `setText` still
    /// replaces the text. Per handle, not per document.
    #[napi(js_name = "setReadOnly")]
    pub fn set_read_only(&mut self, read_only: bool) {
        self.inner.set_read_only(read_only);
    }

    /// Whether the line-number gutter is shown.
    #[napi(js_name = "lineNumbers")]
    pub fn line_numbers(&self) -> bool {
        self.inner.line_numbers()
    }

    /// Shows or hides the line-number gutter. Takes effect on the next
    /// `descriptorJson`.
    #[napi(js_name = "setLineNumbers")]
    pub fn set_line_numbers(&mut self, line_numbers: bool) {
        self.inner.set_line_numbers(line_numbers);
    }

    /// Which undo backend this session's document uses: `"linear"` or
    /// `"tree"` — see [`Self::new`]'s own `undo` doc.
    #[napi(js_name = "undoKind")]
    pub fn undo_kind(&self) -> Option<String> {
        self.inner.undo_kind().map(str::to_string)
    }

    /// The LSP-style id (`"rust"`, `"sql"`, …) of the language currently
    /// highlighted, or `None` if none is attached.
    #[napi]
    pub fn language(&self) -> Option<String> {
        self.inner.language()
    }

    /// Attaches tree-sitter highlighting for `language` (an LSP-style id
    /// like `"rust"`, or a markdown fence name like `"py"`/`"js"`),
    /// replacing whatever was attached before. `None` (an omitted
    /// argument, from JS) detaches highlighting entirely. A no-op when
    /// the document already has that same resolved language attached.
    /// Raises for a language this build has no grammar compiled in for.
    #[napi(js_name = "setLanguage")]
    pub fn set_language(&mut self, language: Option<String>) -> Result<()> {
        self.inner
            .set_language(language.as_deref())
            .map_err(code_editor_error)
    }

    /// The document's whole text.
    #[napi]
    pub fn text(&self) -> String {
        self.inner.text()
    }

    /// Replaces the whole document's text in one undo step.
    #[napi(js_name = "setText")]
    pub fn set_text(&mut self, text: String) {
        self.inner.set_text(&text);
    }

    /// `{anchor: {line, col}, head: {line, col}}` for the primary
    /// selection (a collapsed one is just a cursor, `anchor == head`).
    #[napi]
    pub fn selection(&self) -> serde_json::Value {
        self.inner.selection()
    }

    /// The primary cursor's character offset from the start of the
    /// document.
    #[napi(js_name = "cursorOffset")]
    pub fn cursor_offset(&self) -> u32 {
        self.inner.cursor_offset() as u32
    }

    /// The keymap's current mode label (`"Normal"`, `"Insert"`, `"Command"`
    /// while the built-in `:` line is open, …).
    #[napi(js_name = "modeLabel")]
    pub fn mode_label(&self) -> String {
        self.inner.mode_label()
    }

    /// The active keymap's name: `"vim"` or `"vscode"`.
    #[napi(js_name = "keymapName")]
    pub fn keymap_name(&self) -> String {
        self.inner.keymap_name()
    }

    /// Swaps the active keymap, keeping selections — `"vim"` or
    /// `"vscode"`.
    #[napi(js_name = "setKeymap")]
    pub fn set_keymap(&mut self, keymap: String) -> Result<()> {
        self.inner.set_keymap(&keymap).map_err(code_editor_error)
    }

    /// Which prompt is open right now, if any: `"command"` for the
    /// built-in `:` line, `"search_forward"`/`"search_backward"` for
    /// `/`/`?`, or `null` when none is open.
    #[napi(js_name = "promptKind")]
    pub fn prompt_kind(&self) -> Option<String> {
        self.inner.prompt_kind().map(str::to_string)
    }

    /// The text typed into the open prompt so far, without its leading
    /// `:`/`/`/`?` glyph — `null` when no prompt is open.
    #[napi(js_name = "promptInput")]
    pub fn prompt_input(&self) -> Option<String> {
        self.inner.prompt_input()
    }

    /// The open prompt's own cursor, as a byte offset into
    /// `promptInput` — `null` when no prompt is open.
    #[napi(js_name = "promptCursor")]
    pub fn prompt_cursor(&self) -> Option<u32> {
        self.inner.prompt_cursor().map(|c| c as u32)
    }

    /// Opens the built-in search prompt with no key to synthesize —
    /// `forward` true for `/`, false for `?` — for a host's own Find/
    /// Find Previous menu item or toolbar button.
    #[napi(js_name = "openSearch")]
    pub fn open_search(&mut self, forward: bool) {
        self.inner.open_search(forward);
    }

    /// Closes whichever prompt is open without acting on it, the same as
    /// the user pressing Escape while typing one — for a host's own
    /// Cancel affordance with no key to synthesize.
    #[napi(js_name = "cancelPrompt")]
    pub fn cancel_prompt(&mut self) {
        self.inner.cancel_prompt();
    }

    /// Informs the session of the real rendered viewport size, in cells.
    /// Optional: scroll-to-cursor behaves reasonably without it (a
    /// 200-line floor keeps `descriptorJson` painting a full first
    /// frame), this just sharpens it once the host knows its own layout.
    #[napi(js_name = "setViewportSize")]
    pub fn set_viewport_size(&mut self, rows: u32, cols: u32) {
        self.inner.set_viewport_size(rows as usize, cols as usize);
    }

    /// Whether the view wraps long lines at the viewport edge instead of
    /// scrolling horizontally.
    #[napi]
    pub fn wrap(&self) -> bool {
        self.inner.wrap()
    }

    /// Turns line wrap on or off. Takes effect on the next
    /// `descriptorJson`.
    #[napi(js_name = "setWrap")]
    pub fn set_wrap(&mut self, wrap: bool) {
        self.inner.set_wrap(wrap);
    }

    /// Records `start..=end` as a fold region without opening or closing
    /// it.
    #[napi(js_name = "defineFold")]
    pub fn define_fold(&mut self, start: u32, end: u32) {
        self.inner.define_fold(start as usize, end as usize);
    }

    /// Closes the fold `start..=end`, hiding `start+1..=end` under the
    /// always-visible header `start`.
    #[napi(js_name = "closeFold")]
    pub fn close_fold(&mut self, start: u32, end: u32) {
        self.inner.close_fold(start as usize, end as usize);
    }

    /// Opens (reveals) the fold whose header is `start`, keeping its
    /// definition for a later reclose.
    #[napi(js_name = "openFold")]
    pub fn open_fold(&mut self, start: u32) {
        self.inner.open_fold(start as usize);
    }

    /// Opens every fold in the view, keeping every definition.
    #[napi(js_name = "openAllFolds")]
    pub fn open_all_folds(&mut self) {
        self.inner.open_all_folds();
    }

    /// `{start, end}` for the closed fold whose header is `line`, or
    /// `null`.
    #[napi(js_name = "foldAt")]
    pub fn fold_at(&self, line: u32) -> serde_json::Value {
        self.inner.fold_at(line as usize)
    }

    /// Toggles the fold at `line`, like vim's `za`: opens the closed
    /// fold around `line` if there is one; otherwise closes the
    /// innermost fold already defined there, or — when nothing is
    /// defined yet — an indent-derived range. Returns whether the view's
    /// fold state changed.
    #[napi(js_name = "toggleFold")]
    pub fn toggle_fold(&mut self, line: u32) -> bool {
        self.inner.toggle_fold(line as usize)
    }

    /// The column width the per-line indent guides in `descriptorJson`
    /// draw a rule at every multiple of — `0` (the default) draws none.
    #[napi(js_name = "indentWidth")]
    pub fn indent_width(&self) -> u32 {
        self.inner.indent_width() as u32
    }

    /// Sets `indentWidth`. Takes effect on the next `descriptorJson`.
    #[napi(js_name = "setIndentWidth")]
    pub fn set_indent_width(&mut self, indent_width: u32) {
        self.inner.set_indent_width(indent_width as usize);
    }

    /// Adds a diagnostic over the buffer span `startLine:startCol` ..
    /// `endLine:endCol`, painted through `descriptorJson`'s per-line
    /// `diagnostics`/`diagnostic_gutter`, and shifted (or dropped) with
    /// later edits. `severity` is one of `"error"`/`"warning"`/
    /// `"information"`/`"hint"` (LSP's own four, worst first). Throws for
    /// any other string. Returns the id a later `removeDiagnostic` takes
    /// it back out with, as an `i64` rather than a bare `u64` — same
    /// `applyOnQuit`/`endPowerSaveBlock` story in `lib.rs`: napi-rs maps
    /// `i64` to/from a JS `number`, and this session's own decoration ids
    /// fit well inside `i64::MAX` in practice.
    #[napi(js_name = "setDiagnostic")]
    pub fn set_diagnostic(
        &mut self,
        start_line: u32,
        start_col: u32,
        end_line: u32,
        end_col: u32,
        severity: String,
        message: String,
    ) -> Result<i64> {
        let id = self
            .inner
            .set_diagnostic(
                (
                    (start_line as usize, start_col as usize),
                    (end_line as usize, end_col as usize),
                ),
                &severity,
                message,
            )
            .map_err(code_editor_error)?;
        Ok(id as i64)
    }

    /// Removes the diagnostic `setDiagnostic` returned `id` for. Returns
    /// whether it was still there to remove.
    #[napi(js_name = "removeDiagnostic")]
    pub fn remove_diagnostic(&mut self, id: i64) -> bool {
        self.inner.remove_diagnostic(id as u64)
    }

    /// Drops every diagnostic at once.
    #[napi(js_name = "clearDiagnostics")]
    pub fn clear_diagnostics(&mut self) {
        self.inner.clear_diagnostics();
    }

    /// Every diagnostic currently anchored to the document, in no
    /// particular order; every `id` is a plain JS `number`.
    #[napi]
    pub fn diagnostics(&self) -> serde_json::Value {
        self.inner.diagnostics()
    }

    /// Sets `line`'s inline annotation (virtual text shown after its
    /// content — git blame, a plugin's own commentary, …), replacing
    /// whatever annotation was on that line before — painted through
    /// `descriptorJson`'s per-line `annotation_runs`. Returns the id a
    /// later `removeAnnotation` takes it back out with — see
    /// `setDiagnostic`'s own doc for why this is an `i64`.
    #[napi(js_name = "setAnnotation")]
    pub fn set_annotation(&mut self, line: u32, text: String) -> i64 {
        self.inner.set_annotation(line as usize, text) as i64
    }

    /// Removes the annotation `setAnnotation` returned `id` for. Returns
    /// whether it was still there to remove.
    #[napi(js_name = "removeAnnotation")]
    pub fn remove_annotation(&mut self, id: i64) -> bool {
        self.inner.remove_annotation(id as u64)
    }

    /// Drops every annotation at once.
    #[napi(js_name = "clearAnnotations")]
    pub fn clear_annotations(&mut self) {
        self.inner.clear_annotations();
    }

    /// Every annotation currently anchored to the document, in no
    /// particular order; every `id` is a plain JS `number`.
    #[napi]
    pub fn annotations(&self) -> serde_json::Value {
        self.inner.annotations()
    }

    /// `{open: {line, col}, close: {line, col}}` for the `()`/`[]`/`{}`
    /// pair the primary cursor sits on right now, or `null` if it isn't
    /// on one, or that one has no match in the buffer. Buffer positions,
    /// independent of which rows are currently scrolled into view —
    /// unlike `descriptorJson`'s own `bracket_match_positions`, which is
    /// already mapped onto (and dropped when either side scrolls past)
    /// the visible viewport.
    #[napi(js_name = "bracketMatch")]
    pub fn bracket_match(&self) -> serde_json::Value {
        self.inner.bracket_match()
    }

    /// Undoes one step of the document's history, independent of the
    /// active keymap — the same session `u`/`Ctrl-R` (vim) or `Ctrl-Z`
    /// (VS Code) reach through their own keymap grammar, callable
    /// directly for a host's own Edit-menu/toolbar item with no key to
    /// synthesize — see `EditorWidget::undo`. Returns whether there was
    /// anything to undo.
    #[napi]
    pub fn undo(&mut self) -> bool {
        self.inner.undo()
    }

    /// [`CodeEditorHandle::undo`]'s counterpart — see `EditorWidget::redo`.
    #[napi]
    pub fn redo(&mut self) -> bool {
        self.inner.redo()
    }

    /// Replaces every selection with one spanning the whole document —
    /// the "Select All" a host's own Edit menu wants, independent of
    /// either keymap's own grammar — see `EditorWidget::select_all`.
    #[napi(js_name = "selectAll")]
    pub fn select_all(&mut self) {
        self.inner.select_all();
    }

    /// The primary selection's plain text, or `None` for a bare cursor —
    /// for a host's own Copy/Cut menu action to hand to its real system
    /// clipboard (there is no clipboard access through this binding
    /// itself) alongside [`CodeEditorHandle::copy`]/[`CodeEditorHandle::cut`] —
    /// see `EditorWidget::selected_text`.
    #[napi(js_name = "selectedText")]
    pub fn selected_text(&self) -> Option<String> {
        self.inner.selected_text()
    }

    /// Marks the primary selection's text copied on the session's own
    /// in-process clipboard, mirroring what a keymap-driven `Ctrl-C`/`y`
    /// would leave there — so a later keymap-driven paste (vim's `p`, VS
    /// Code's `Ctrl-V`) sees it even when the host never calls
    /// `paste()` itself. `False` (a no-op) if the primary selection is a
    /// bare cursor — see `EditorWidget::copy`.
    #[napi]
    pub fn copy(&mut self) -> bool {
        self.inner.copy()
    }

    /// [`CodeEditorHandle::copy`]'s text, then deletes it as one undo
    /// step. `False` (a no-op) under the same condition as `copy()` — see
    /// `EditorWidget::cut`.
    #[napi]
    pub fn cut(&mut self) -> bool {
        self.inner.cut()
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
        self.inner.paste(text)
    }

    /// Replaces the half-open character range `start..end` — the same
    /// offset convention as `cursorOffset` — with `text`, as one undo
    /// step, leaving the cursor just after it. For a completion popup's
    /// "accept" action: replace the typed prefix `wordAtCursor` found
    /// with the chosen item's full text, in place of synthesizing one
    /// Backspace key event per prefix character and a separate `paste`.
    /// `start`/`end` are clamped to the document's length and swapped if
    /// `start > end`, rather than throwing — see
    /// `EditorWidget::replace_range`'s own doc for why. Returns whether
    /// the document's text actually changed.
    #[napi(js_name = "replaceRange")]
    pub fn replace_range(&mut self, start: u32, end: u32, text: String) -> bool {
        self.inner
            .replace_range(start as usize, end as usize, &text)
    }

    /// `{prefix, start}`: the identifier run (alphanumeric or `_`)
    /// immediately before the primary cursor, and the character offset —
    /// `cursorOffset`'s own convention, ready for `replaceRange`'s own
    /// `start` — where it begins. `{prefix: "", start: }` the cursor's
    /// own offset when the cursor has no such character right before it.
    #[napi(js_name = "wordAtCursor")]
    pub fn word_at_cursor(&self) -> serde_json::Value {
        self.inner.word_at_cursor()
    }

    /// The `quadraui::primitives::editor::Editor` descriptor for the
    /// session's current state. The caller (`codeEditor.ts`) overwrites
    /// `id` with the real wire node id before handing it to the
    /// renderer.
    #[napi(js_name = "descriptorJson")]
    pub fn descriptor_json(&self) -> serde_json::Value {
        self.inner.descriptor_json()
    }

    /// Feeds one app-level `UiEvent` (as `AppOptions.onEvent`/the test
    /// harness's own event payload already shapes it) into the session —
    /// a no-op reporting `consumed: false` for an event this session has
    /// nothing to do with. Consumes a `KeyPressed`/`CharTyped`, and a
    /// pointer press, drag, double-click or wheel scroll already
    /// resolved into an `Editor`-tagged event — this never checks that
    /// event's own literal target id against anything (this handle has
    /// no real node id of its own to compare against), so a caller with
    /// more than one `CodeEditor` on screen has to pick which one's
    /// `handleEvent` an event reaches itself, exactly like it already
    /// must for a `KeyPressed`, which carries no target at all;
    /// `codeEditor.ts`'s own `Document.handleKey` doc has the recipe.
    /// `includeText` (default `true`, for a
    /// caller that hasn't moved off the old whole-document payload)
    /// fetches the document's full text into the result's `text` field;
    /// `false` never does, not even on a real edit — see
    /// `quadraui_binding_core::code_editor`'s own module doc for why
    /// that's the shape a caller handling a very large document should
    /// use. Either way, `edits`/`version` are always populated:
    ///
    /// ```text
    /// {
    ///   consumed: bool,
    ///   version: number,
    ///   edits: [{op: "insert", pos: {line, col}, text: string}
    ///          | {op: "delete", start: {line, col}, end: {line, col}}],
    ///   editsComplete: bool,  // false: "edits" is missing its oldest entries -- re-fetch text() instead
    ///   textChanged: bool, text: string | null,   // only non-null if includeText
    ///   selectionChanged: bool, selection: Selection,
    ///   modeChanged: bool, mode: string,
    ///   commands: [{name, args}],
    ///   hostCommands: [{name, args}],
    ///   message: string | null,
    /// }
    /// ```
    #[napi(js_name = "handleEvent")]
    pub fn handle_event(
        &mut self,
        event: serde_json::Value,
        include_text: Option<bool>,
    ) -> serde_json::Value {
        let result = self
            .inner
            .handle_event(&event, include_text.unwrap_or(true));
        camel_case_result(result)
    }
}
