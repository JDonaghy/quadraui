//! `CodeEditor`/`Document`: one shared implementation of the persistent
//! `quadraui::app::EditorWidget` session (the real vim/VS Code keymap
//! engine, undo, and the built-in `:`/`/`/`?` command line — see that
//! type's own module doc) every native binding exposes as a standalone
//! class — `quadraui-py`'s `CodeEditorHandle` and `quadraui-node`'s
//! `CodeEditorHandle` are both thin wrappers over [`CodeEditorHandle`]
//! here, decoding their own host language's event shape into the
//! `serde_json::Value` this module already speaks and re-encoding this
//! module's [`HandleEventResult`] back out.
//!
//! Unlike every other type this crate wires up, [`CodeEditorHandle`] has
//! no dependency on this crate's own `BindingHost`/`InteractionEngine`
//! machinery: a `Document`'s real state is this widget, not anything on
//! the headless render pipeline. A binding's `CodeEditor()` builder
//! renders [`CodeEditorHandle::descriptor_json`]'s result as the same
//! `"editor"` wire leaf its own `Editor()` builder already builds by hand
//! (same `quadraui::primitives::editor::Editor` fields, serialized
//! straight off that real struct instead of hand-assembled) — painting is
//! unchanged from that builder's own native leaf; only where the
//! descriptor's data comes from differs. Keyboard input reaches
//! [`CodeEditorHandle::handle_event`] the same way a binding's own
//! `Editor()` doc prescribes for a "typed-in buffer": as the plain
//! top-level `KeyPressed`/`CharTyped` event an app's own event handler
//! already receives for a focused, unclaimed key.
//!
//! **Pointer press/drag/double-click and wheel scroll reach the same
//! method.** The generic native-leaf pointer routing every binding host
//! runs for the `"editor"` wire leaf (`engine`'s `InteractionEngine`)
//! already resolves such a gesture into a [`quadraui::event::UiEvent::Editor`],
//! which [`EditorWidget::translate_input`] turns into an [`EditorInput`].
//! That event's target id is not checked: the widget carries the internal
//! [`CODE_EDITOR_HANDLE_ID`], not the wire node id, so — as for a
//! `KeyPressed` — a caller filters by id before calling
//! [`CodeEditorHandle::handle_event`].
//!
//! **The change event is lean by default.** [`CodeEditorHandle::handle_event`]
//! never calls [`EditorWidget::text`] (a full-document `String` copy) to
//! learn whether anything changed: [`quadraui_editor::Document::revision`]
//! answers that in O(1), bumped on every successful edit *and* on every
//! undo/redo (which restore a whole snapshot rather than replaying
//! edits, so [`quadraui_editor::Document::take_pending_edits`] alone
//! can't see them). [`HandleEventResult::edits`] carries the edits a key
//! actually made (empty for an undo/redo, which has no single-edit
//! diff to report); [`HandleEventResult::version`] is the document's new
//! revision. A caller that needs the whole text back — the old payload
//! every binding sent on every key — passes `include_text: true`, or
//! calls [`CodeEditorHandle::text`] on request; the default keeps a
//! 100k-line document's full text off the wire on every keystroke.

use std::cell::{Ref, RefMut};
use std::fmt;

#[cfg(feature = "syntax")]
use quadraui::app::quadraui_editor::Document;
use quadraui::app::quadraui_editor::{
    decorations::bracket_match, view::FoldRegion, DecorationId, Diagnostic, DiagnosticSeverity,
    DocumentId, Keymap, UndoKind, View, VimKeymap, VsCodeKeymap,
};
use quadraui::app::{EditorInput, EditorWidget};
use quadraui::event::{Rect, UiEvent};
use quadraui::types::WidgetId;
#[cfg(feature = "syntax")]
use quadraui_syntax::{Syntax, SyntaxLanguage};
use quadraui_text::{Edit, Effect, Pos, Range};
use serde::Serialize;

/// The fixed internal `quadraui::types::WidgetId` every [`CodeEditorHandle`]
/// is addressed by. Never seen by a script: a binding's `CodeEditor()`
/// overwrites [`CodeEditorHandle::descriptor_json`]'s own `id` field with
/// the real wire node id on every render, the same way its `Editor()`
/// does for its hand-built payload.
pub const CODE_EDITOR_HANDLE_ID: &str = "code-editor";

/// A [`CodeEditorHandle`] construction/mutation failure — a binding maps
/// this to its own exception type (`quadraui-py`'s `ValueError`,
/// `quadraui-node`'s `napi::Error`).
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeEditorError {
    /// `keymap=`/`set_keymap` named something other than `"vim"`/`"vscode"`.
    InvalidKeymap(String),
    /// `undo=` named something other than `"linear"`/`"tree"`.
    InvalidUndoKind(String),
    /// `language=`/`set_language` named a language this build has no
    /// grammar compiled in for. `known` is every language id this build
    /// does have, for an error message that says what *is* available.
    UnknownLanguage { got: String, known: Vec<String> },
    /// `set_diagnostic`'s `severity` named something other than
    /// `"error"`/`"warning"`/`"information"`/`"hint"`.
    InvalidDiagnosticSeverity(String),
}

impl fmt::Display for CodeEditorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CodeEditorError::InvalidKeymap(got) => {
                write!(f, "keymap must be \"vim\" or \"vscode\", got {got:?}")
            }
            CodeEditorError::InvalidUndoKind(got) => {
                write!(f, "undo must be \"linear\" or \"tree\", got {got:?}")
            }
            CodeEditorError::UnknownLanguage { got, known } => write!(
                f,
                "unknown language {got:?} -- this build has: {}",
                known.join(", ")
            ),
            CodeEditorError::InvalidDiagnosticSeverity(got) => write!(
                f,
                "severity must be \"error\", \"warning\", \"information\" or \"hint\", got {got:?}"
            ),
        }
    }
}

impl std::error::Error for CodeEditorError {}

/// Resolves an `undo=` string to the [`UndoKind`] it names. `None` (the
/// default, unset) means [`UndoKind::Linear`] —
/// `EditorWidget::new`'s own default; see that constructor's doc for why.
fn resolve_undo_kind(name: Option<&str>) -> Result<UndoKind, CodeEditorError> {
    match name {
        None | Some("linear") => Ok(UndoKind::Linear),
        Some("tree") => Ok(UndoKind::Tree),
        Some(other) => Err(CodeEditorError::InvalidUndoKind(other.to_string())),
    }
}

/// Resolves a `keymap=`/`set_keymap` string to the fresh [`Keymap`] it
/// names — shared by [`CodeEditorHandle::new`] (where `keymap.unwrap_or("vim")`
/// is the name to resolve) and [`CodeEditorHandle::set_keymap`].
fn resolve_keymap(name: &str) -> Result<Box<dyn Keymap>, CodeEditorError> {
    match name {
        "vim" => Ok(Box::new(VimKeymap::new(Default::default()))),
        "vscode" => Ok(Box::new(VsCodeKeymap::new(Default::default()))),
        other => Err(CodeEditorError::InvalidKeymap(other.to_string())),
    }
}

/// Resolves a `language=` string (an LSP-style id like `"rust"`, or a
/// markdown fence name like `"py"`/`"js"`) to a [`SyntaxLanguage`] this
/// build has a grammar for — `Err` names every language this build
/// actually has compiled in, so an unsupported language is a clear error
/// rather than a silent "no highlighting".
#[cfg(feature = "syntax")]
fn resolve_language(name: &str) -> Result<SyntaxLanguage, CodeEditorError> {
    SyntaxLanguage::from_language_id(name)
        .or_else(|| SyntaxLanguage::from_name(name))
        .ok_or_else(|| CodeEditorError::UnknownLanguage {
            got: name.to_string(),
            known: SyntaxLanguage::ALL
                .iter()
                .map(|l| l.language_id().to_string())
                .collect(),
        })
}

/// Resolves a `set_diagnostic` `severity=` string to the
/// [`DiagnosticSeverity`] it names — LSP's own four, lowercase.
fn resolve_diagnostic_severity(name: &str) -> Result<DiagnosticSeverity, CodeEditorError> {
    match name {
        "error" => Ok(DiagnosticSeverity::Error),
        "warning" => Ok(DiagnosticSeverity::Warning),
        "information" => Ok(DiagnosticSeverity::Information),
        "hint" => Ok(DiagnosticSeverity::Hint),
        other => Err(CodeEditorError::InvalidDiagnosticSeverity(
            other.to_string(),
        )),
    }
}

/// [`resolve_diagnostic_severity`]'s inverse, for [`CodeEditorHandle::diagnostics`].
fn diagnostic_severity_name(severity: DiagnosticSeverity) -> &'static str {
    match severity {
        DiagnosticSeverity::Error => "error",
        DiagnosticSeverity::Warning => "warning",
        DiagnosticSeverity::Information => "information",
        DiagnosticSeverity::Hint => "hint",
    }
}

/// The [`DocumentId`] `widget`'s session view shows — `None` only if the
/// session/view this [`CodeEditorHandle`] was built with is somehow gone,
/// which never happens through this module's own constructor.
fn doc_id_of(widget: &EditorWidget) -> Option<DocumentId> {
    Some(widget.session().view(widget.view_id())?.document())
}

/// The document `widget`'s session view shows, mutably — see
/// [`doc_id_of`] for when this is `None`.
#[cfg(feature = "syntax")]
fn document_mut(widget: &mut EditorWidget) -> Option<RefMut<'_, Document>> {
    let doc_id = doc_id_of(widget)?;
    RefMut::filter_map(widget.session_mut(), |s| s.document_mut(doc_id)).ok()
}

/// `widget`'s own [`View`], read-only.
fn view_ref(widget: &EditorWidget) -> Option<Ref<'_, View>> {
    let view_id = widget.view_id();
    Ref::filter_map(widget.session(), |s| s.view(view_id)).ok()
}

/// The mutable counterpart of [`view_ref`].
fn view_mut(widget: &mut EditorWidget) -> Option<RefMut<'_, View>> {
    let view_id = widget.view_id();
    RefMut::filter_map(widget.session_mut(), |s| s.view_mut(view_id)).ok()
}

/// The LSP-style language id (`"rust"`, `"sql"`, …) of whatever
/// [`Syntax`] `widget`'s document currently has attached, or `None` if it
/// has none.
#[cfg(feature = "syntax")]
fn language_id_of(widget: &EditorWidget) -> Option<String> {
    let doc_id = doc_id_of(widget)?;
    widget
        .session()
        .document(doc_id)?
        .syntax()
        .map(|syntax| syntax.language_id().to_string())
}

/// The [`EditorInput`] [`CodeEditorHandle::handle_event`] feeds
/// `widget.update` for `event` (a `KeyPressed`/`CharTyped` or a resolved
/// `UiEvent::Editor`), or `None` for one it has nothing to do with. A
/// `UiEvent::Editor` is re-addressed to [`CODE_EDITOR_HANDLE_ID`] (see this
/// module's doc), and the sibling top-level `"hit"` key the pointer routing
/// adds to a drag-continuation event is stripped, since `UiEvent`'s
/// `Deserialize` rejects it.
fn input_for(widget: &EditorWidget, event: &serde_json::Value) -> Option<EditorInput> {
    let mut event = event.clone();
    if let serde_json::Value::Object(fields) = &mut event {
        fields.remove("hit");
    }
    let ui: UiEvent = serde_json::from_value(event).ok()?;
    let ui = match ui {
        UiEvent::Editor(_, editor_event) => {
            UiEvent::Editor(WidgetId::new(CODE_EDITOR_HANDLE_ID), editor_event)
        }
        other => other,
    };
    widget.translate_input(&ui)
}

/// `{"anchor": {"line", "col"}, "head": {"line", "col"}}` for the
/// primary selection (a collapsed one is just a cursor, `anchor == head`),
/// or `Value::Null` if the session has none.
fn selection_json(widget: &EditorWidget) -> serde_json::Value {
    let Some(selections) = widget.selections() else {
        return serde_json::Value::Null;
    };
    let primary = selections.primary();
    serde_json::json!({
        "anchor": { "line": primary.anchor.line, "col": primary.anchor.col },
        "head": { "line": primary.head.line, "col": primary.head.col },
    })
}

/// A buffer position on the wire: `quadraui_text::Pos`'s own two fields,
/// named the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PosWire {
    pub line: usize,
    pub col: usize,
}

impl From<Pos> for PosWire {
    fn from(pos: Pos) -> Self {
        PosWire {
            line: pos.line,
            col: pos.col,
        }
    }
}

/// `{"start", "end"}` for a fold region, or `Value::Null`.
fn fold_region_json(region: Option<&FoldRegion>) -> serde_json::Value {
    match region {
        Some(r) => serde_json::json!({ "start": r.start, "end": r.end }),
        None => serde_json::Value::Null,
    }
}

/// One entry of [`CodeEditorHandle::diagnostics`] — a
/// [`quadraui_editor::decorations::Decorations::diagnostics`] layer entry
/// with its [`DecorationId`] flattened to a plain `u64` for the wire.
#[derive(Debug, Clone, Serialize)]
pub struct DiagnosticWire {
    pub id: u64,
    pub start: PosWire,
    pub end: PosWire,
    pub severity: String,
    pub message: String,
}

/// One entry of [`CodeEditorHandle::annotations`] — a
/// [`quadraui_editor::decorations::Decorations::blame`] layer entry (the
/// layer that feeds `EditorLine::annotation_runs` — see
/// [`CodeEditorHandle::set_annotation`]'s own doc), with its
/// [`DecorationId`] flattened to a plain `u64` for the wire.
#[derive(Debug, Clone, Serialize)]
pub struct AnnotationWire {
    pub id: u64,
    pub line: usize,
    pub text: String,
}

/// One [`Edit`] on the wire — [`HandleEventResult::edits`]'s element
/// type. `#[non_exhaustive]` because [`Edit`] itself is: a future variant
/// there must not be a breaking change for a `match` on this that already
/// has a wildcard arm.
#[non_exhaustive]
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum EditWire {
    Insert { pos: PosWire, text: String },
    Delete { start: PosWire, end: PosWire },
}

impl From<&Edit> for EditWire {
    fn from(edit: &Edit) -> Self {
        match edit {
            Edit::Insert { pos, text } => EditWire::Insert {
                pos: (*pos).into(),
                text: text.clone(),
            },
            Edit::Delete { range } => EditWire::Delete {
                start: range.start.into(),
                end: range.end.into(),
            },
            // `Edit` is `#[non_exhaustive]`: a future variant reports as
            // a whole-document replace rather than failing to build a
            // wire payload at all — a caller decoding `edits` already
            // has to fall back to `CodeEditorHandle::text` for an
            // undo/redo's empty `edits` list, so this is the same
            // "re-fetch the whole document" recovery, just forced.
            _ => EditWire::Delete {
                start: PosWire { line: 0, col: 0 },
                end: PosWire { line: 0, col: 0 },
            },
        }
    }
}

/// One `(name, args)` command pair on the wire — a submitted `:` line's
/// own unhandled [`Effect::HostCommand`], or one routed straight to
/// `EditorHost::unknown_command` bypassing the command line.
#[derive(Debug, Clone, Serialize)]
pub struct CommandWire {
    pub name: String,
    pub args: Vec<String>,
}

/// [`CodeEditorHandle::handle_event`]'s result — see the module doc for
/// why `text`/`edits` are shaped the way they are.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct HandleEventResult {
    /// Whether `event` was a `KeyPressed`/`CharTyped` this session
    /// consumed. Every other field is a harmless default (`0`/`""`/
    /// empty/`null`), not this call's prior value, when this is
    /// `false` — see [`HandleEventResult::not_consumed`].
    pub consumed: bool,
    /// The document's [`Document::revision`] after this call — unchanged
    /// from before the call when `!text_changed`.
    pub version: u64,
    /// The edits this call actually made to the buffer, in order. Empty
    /// for a key that changed nothing, *and* for an undo/redo (which
    /// restores a whole snapshot rather than replaying edits) even
    /// though `text_changed` is `true` for one — see [`version`](Self::version).
    pub edits: Vec<EditWire>,
    /// Whether `edits` is the complete, in-order record of every edit
    /// this call's key made — `false` means one key produced more edits
    /// than the session's internal buffer keeps (a huge multi-cursor
    /// operation, a `:%s/…/…/g` across a very large document), the
    /// oldest of which were dropped before this call could report them.
    /// A caller applying `edits` incrementally to its own mirror of the
    /// document must treat `false` the same way it already treats an
    /// undo/redo's always-empty `edits`: the mirror is now wrong, so
    /// re-fetch the whole document with [`CodeEditorHandle::text`] (or
    /// pass `include_text: true` next time) instead of trusting `edits`
    /// alone.
    pub edits_complete: bool,
    pub text_changed: bool,
    /// The document's whole text after this call — only present when the
    /// caller passed `include_text: true` to
    /// [`CodeEditorHandle::handle_event`]. `None` otherwise, including
    /// when `!text_changed`; always serialized (as `null` when `None`) so
    /// every binding's result carries the key.
    pub text: Option<String>,
    pub selection_changed: bool,
    pub selection: serde_json::Value,
    pub mode_changed: bool,
    pub mode: String,
    pub commands: Vec<CommandWire>,
    pub host_commands: Vec<CommandWire>,
    pub message: Option<String>,
}

impl HandleEventResult {
    /// The result for an `event` that wasn't a `KeyPressed`/`CharTyped`
    /// this session has anything to do with — every other field left at
    /// a harmless default (`0`/`""`/empty/`null`), not this call's prior
    /// value, since a caller must check `consumed` before reading any of
    /// them.
    fn not_consumed() -> Self {
        HandleEventResult {
            consumed: false,
            version: 0,
            edits: Vec::new(),
            edits_complete: true,
            text_changed: false,
            text: None,
            selection_changed: false,
            selection: serde_json::Value::Null,
            mode_changed: false,
            mode: String::new(),
            commands: Vec::new(),
            host_commands: Vec::new(),
            message: None,
        }
    }
}

/// A persistent `quadraui::app::EditorWidget` session: a real vim/VS Code
/// engine with undo and the built-in `:`/`/`/`?` command line, addressed
/// by the one implementation every binding's own `CodeEditorHandle` wraps.
pub struct CodeEditorHandle {
    widget: EditorWidget,
}

impl CodeEditorHandle {
    /// A fresh session on `text`, driven by `keymap` (`"vim"` or
    /// `"vscode"`, defaulting to `"vim"`), with `undo` (`"linear"` or
    /// `"tree"`, defaulting to `"linear"`) as the document's undo
    /// backend — see `EditorWidget::new_with_undo_kind`'s own doc for the
    /// tradeoff. `language`, if given, attaches tree-sitter highlighting
    /// for it up front — see [`Self::set_language`]. `line_numbers`
    /// shows or hides the line-number gutter — see
    /// [`Self::set_line_numbers`].
    pub fn new(
        text: &str,
        keymap: Option<&str>,
        language: Option<&str>,
        undo: Option<&str>,
        line_numbers: bool,
    ) -> Result<Self, CodeEditorError> {
        let undo_kind = resolve_undo_kind(undo)?;
        let keymap_box = resolve_keymap(keymap.unwrap_or("vim"))?;
        let widget =
            EditorWidget::new_with_undo_kind(CODE_EDITOR_HANDLE_ID, text, keymap_box, undo_kind)
                .with_line_numbers(line_numbers);
        #[cfg(feature = "syntax")]
        let widget = match language {
            Some(language) => widget.with_language(resolve_language(language)?),
            None => widget,
        };
        #[cfg(not(feature = "syntax"))]
        let _ = language;
        Ok(Self { widget })
    }

    /// Which undo backend this session's document uses: `"linear"` or
    /// `"tree"` — see [`Self::new`]'s own `undo` doc.
    pub fn undo_kind(&self) -> Option<&'static str> {
        let doc_id = doc_id_of(&self.widget)?;
        match self.widget.session().document(doc_id)?.undo_kind() {
            UndoKind::Linear => Some("linear"),
            UndoKind::Tree => Some("tree"),
        }
    }

    /// The LSP-style id (`"rust"`, `"sql"`, …) of the language currently
    /// highlighted, or `None` if none is attached.
    ///
    /// Always `None` in a build without this crate's `syntax` feature.
    pub fn language(&self) -> Option<String> {
        #[cfg(feature = "syntax")]
        return language_id_of(&self.widget);
        #[cfg(not(feature = "syntax"))]
        None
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
    /// [`SyntaxLanguage`] (comparing resolved languages, not raw names,
    /// so an alias like `"py"` matches a document already attached via
    /// its canonical id `"python"`) — a declarative caller that
    /// re-resolves `language=` every render never rebuilds the
    /// highlighter or reparses from scratch. `Err` names every language
    /// this build has a grammar compiled in for.
    ///
    /// Without this crate's `syntax` feature (the `wasm32` build, where the
    /// tree-sitter C grammars don't compile) this accepts any name and
    /// leaves the document as plain text.
    pub fn set_language(&mut self, language: Option<&str>) -> Result<(), CodeEditorError> {
        #[cfg(not(feature = "syntax"))]
        let _ = language;
        #[cfg(feature = "syntax")]
        {
            let resolved = language.map(resolve_language).transpose()?;
            let Some(mut doc) = document_mut(&mut self.widget) else {
                return Ok(());
            };
            if doc.syntax().map(|syntax| syntax.language()) != resolved {
                match resolved {
                    Some(lang) => doc.attach_syntax(Syntax::new_for_language(lang)),
                    None => {
                        doc.detach_syntax();
                    }
                }
            }
        }
        Ok(())
    }

    /// Whether the line-number gutter is shown.
    pub fn line_numbers(&self) -> bool {
        self.widget.line_numbers()
    }

    /// Shows or hides the line-number gutter — see
    /// `EditorWidget::set_line_numbers`. Takes effect on the next
    /// [`Self::descriptor_json`].
    pub fn set_line_numbers(&mut self, line_numbers: bool) {
        self.widget.set_line_numbers(line_numbers);
    }

    /// The document's whole text. A binding calls this on request (the
    /// script wants to save, or needs the full content after an
    /// undo/redo whose [`HandleEventResult::edits`] came back empty) —
    /// never automatically on every [`Self::handle_event`]; see this
    /// module's own doc.
    pub fn text(&self) -> String {
        self.widget.text()
    }

    /// Replaces the whole document's text in one undo step — see
    /// `EditorWidget::set_text`. Discards the whole-document
    /// delete-then-insert `EditorWidget::set_text` leaves in the
    /// session's last-edits buffer, the same way every other direct
    /// (non-key) mutation here does — see [`Self::discard_last_edits`] —
    /// so the next [`Self::handle_event`] reports only the edit its own
    /// key made, not this call's whole-document replacement ahead of it.
    pub fn set_text(&mut self, text: &str) {
        self.widget.set_text(text);
        self.discard_last_edits();
    }

    /// `{"anchor": {"line", "col"}, "head": {"line", "col"}}` for the
    /// primary selection (a collapsed one is just a cursor, `anchor ==
    /// head`).
    pub fn selection(&self) -> serde_json::Value {
        selection_json(&self.widget)
    }

    /// The primary cursor's character offset from the start of the
    /// document — see `EditorWidget::cursor_offset`.
    pub fn cursor_offset(&self) -> usize {
        self.widget.cursor_offset()
    }

    /// The keymap's current mode label (`"Normal"`, `"Insert"`, `"Command"`
    /// while the built-in `:` line is open, …) — see
    /// `EditorWidget::mode_label`.
    pub fn mode_label(&self) -> String {
        self.widget.mode_label().to_string()
    }

    /// The active keymap's name: `"vim"` or `"vscode"`.
    pub fn keymap_name(&self) -> String {
        self.widget.keymap_name().to_string()
    }

    /// Swaps the active keymap, keeping selections — `"vim"` or
    /// `"vscode"`. A no-op (`EditorWidget::set_keymap` is called
    /// regardless) when `keymap` already names the active one.
    pub fn set_keymap(&mut self, keymap: &str) -> Result<(), CodeEditorError> {
        self.widget.set_keymap(resolve_keymap(keymap)?);
        Ok(())
    }

    /// Informs the session of the real rendered viewport size, in cells —
    /// see `EditorWidget::set_viewport_size`. Optional: scroll-to-cursor
    /// behaves reasonably without it (a 200-line floor keeps
    /// [`Self::descriptor_json`] painting a full first frame), this just
    /// sharpens it once the host knows its own layout.
    pub fn set_viewport_size(&mut self, rows: usize, cols: usize) {
        self.widget.set_viewport_size(rows, cols);
    }

    /// Whether the view wraps long lines — see `View::wrap`.
    pub fn wrap(&self) -> bool {
        view_ref(&self.widget).is_some_and(|view| view.wrap())
    }

    /// Turns line wrap on/off, effective on the next [`Self::descriptor_json`].
    pub fn set_wrap(&mut self, wrap: bool) {
        if let Some(mut view) = view_mut(&mut self.widget) {
            view.set_wrap(wrap);
        }
    }

    /// Records `start..=end` as a fold region — see `View::define_fold`.
    pub fn define_fold(&mut self, start: usize, end: usize) {
        if let Some(mut view) = view_mut(&mut self.widget) {
            view.define_fold(start, end);
        }
    }

    /// Closes the fold `start..=end` — see `View::close_fold`.
    pub fn close_fold(&mut self, start: usize, end: usize) {
        if let Some(mut view) = view_mut(&mut self.widget) {
            view.close_fold(start, end);
        }
    }

    /// Opens the fold whose header is `start` — see `View::open_fold`.
    pub fn open_fold(&mut self, start: usize) {
        if let Some(mut view) = view_mut(&mut self.widget) {
            view.open_fold(start);
        }
    }

    /// Opens every fold — see `View::open_all_folds`.
    pub fn open_all_folds(&mut self) {
        if let Some(mut view) = view_mut(&mut self.widget) {
            view.open_all_folds();
        }
    }

    /// `{"start", "end"}` for the closed fold at `line`, or `Value::Null`.
    pub fn fold_at(&self, line: usize) -> serde_json::Value {
        fold_region_json(
            view_ref(&self.widget)
                .as_deref()
                .and_then(|v| v.fold_at(line)),
        )
    }

    /// Toggles the fold at `line` like vim's `za` — see `Editor::toggle_fold`.
    pub fn toggle_fold(&mut self, line: usize) -> bool {
        let view_id = self.widget.view_id();
        self.widget.session_mut().toggle_fold(view_id, line)
    }

    /// The column width [`Self::descriptor_json`]'s per-line indent
    /// guides draw a rule at every multiple of — `0` (the default) draws
    /// none — see `EditorWidget::indent_width`.
    pub fn indent_width(&self) -> usize {
        self.widget.indent_width()
    }

    /// Sets [`Self::indent_width`], effective on the next
    /// [`Self::descriptor_json`] — see `EditorWidget::set_indent_width`.
    pub fn set_indent_width(&mut self, indent_width: usize) {
        self.widget.set_indent_width(indent_width);
    }

    /// Adds a diagnostic over the buffer span `start_line:start_col` ..
    /// `end_line:end_col` — see `Decorations::diagnostics`'s own doc for
    /// how it paints (through [`Self::descriptor_json`]'s per-line
    /// `diagnostics`/`diagnostic_gutter`) and shifts (or drops) with
    /// later edits. `severity` is one of `"error"`/`"warning"`/
    /// `"information"`/`"hint"` (LSP's own four, worst first). Returns
    /// the id a later [`Self::remove_diagnostic`] takes it back out with.
    pub fn set_diagnostic(
        &mut self,
        start_line: usize,
        start_col: usize,
        end_line: usize,
        end_col: usize,
        severity: &str,
        message: String,
    ) -> Result<u64, CodeEditorError> {
        let severity = resolve_diagnostic_severity(severity)?;
        let range = Range::new(Pos::new(start_line, start_col), Pos::new(end_line, end_col));
        let id = self
            .widget
            .decorations_mut()
            .diagnostics
            .insert(range, Diagnostic { severity, message });
        Ok(id.into_raw())
    }

    /// Removes the diagnostic [`Self::set_diagnostic`] returned `id` for.
    /// Returns whether it was still there to remove.
    pub fn remove_diagnostic(&mut self, id: u64) -> bool {
        self.widget
            .decorations_mut()
            .diagnostics
            .remove(DecorationId::from_raw(id))
            .is_some()
    }

    /// Drops every diagnostic at once.
    pub fn clear_diagnostics(&mut self) {
        self.widget.decorations_mut().diagnostics.clear();
    }

    /// Every diagnostic currently anchored to the document, in no
    /// particular order.
    pub fn diagnostics(&self) -> Vec<DiagnosticWire> {
        self.widget
            .decorations()
            .diagnostics
            .iter()
            .map(|(id, range, diag)| DiagnosticWire {
                id: id.into_raw(),
                start: range.start.into(),
                end: range.end.into(),
                severity: diagnostic_severity_name(diag.severity).to_string(),
                message: diag.message.clone(),
            })
            .collect()
    }

    /// Sets `line`'s inline annotation (virtual text shown after its
    /// content — git blame, a plugin's own commentary, …), replacing
    /// whatever annotation was on that line before. Backed by
    /// `Decorations::blame`, the layer [`Self::descriptor_json`]'s
    /// per-line `annotation_runs` paints from (`EditorWidget::decorate_line`'s
    /// own doc) — named `set_annotation` here, not `set_blame`, since
    /// nothing about this binding's surface requires the text to be git
    /// blame. Returns the id a later [`Self::remove_annotation`] takes it
    /// back out with.
    pub fn set_annotation(&mut self, line: usize, text: String) -> u64 {
        let blame = &mut self.widget.decorations_mut().blame;
        let stale: Vec<DecorationId> = blame
            .iter()
            .filter(|(_, range, _)| range.start.line == line)
            .map(|(id, _, _)| id)
            .collect();
        for id in stale {
            blame.remove(id);
        }
        let range = Range::new(Pos::new(line, 0), Pos::new(line, 0));
        blame.insert(range, text).into_raw()
    }

    /// Removes the annotation [`Self::set_annotation`] returned `id` for.
    /// Returns whether it was still there to remove.
    pub fn remove_annotation(&mut self, id: u64) -> bool {
        self.widget
            .decorations_mut()
            .blame
            .remove(DecorationId::from_raw(id))
            .is_some()
    }

    /// Drops every annotation at once.
    pub fn clear_annotations(&mut self) {
        self.widget.decorations_mut().blame.clear();
    }

    /// Every annotation currently anchored to the document, in no
    /// particular order.
    pub fn annotations(&self) -> Vec<AnnotationWire> {
        self.widget
            .decorations()
            .blame
            .iter()
            .map(|(id, range, text)| AnnotationWire {
                id: id.into_raw(),
                line: range.start.line,
                text: text.clone(),
            })
            .collect()
    }

    /// `{"open": {"line", "col"}, "close": {"line", "col"}}` for the
    /// `()`/`[]`/`{}` pair the primary cursor sits on right now, or
    /// `Value::Null` if it isn't on one, or that one has no match in the
    /// buffer — see `quadraui_editor::decorations::bracket_match::find_match`.
    /// Buffer positions, independent of which rows are currently
    /// scrolled into view — unlike [`Self::descriptor_json`]'s own
    /// `bracket_match_positions`, which is already mapped onto (and
    /// dropped when either side scrolls past) the visible viewport.
    pub fn bracket_match(&self) -> serde_json::Value {
        let Some(head) = self.widget.selections().map(|s| s.primary().head) else {
            return serde_json::Value::Null;
        };
        let Some(doc_id) = doc_id_of(&self.widget) else {
            return serde_json::Value::Null;
        };
        let session = self.widget.session();
        let Some(doc) = session.document(doc_id) else {
            return serde_json::Value::Null;
        };
        match bracket_match::find_match(doc, head) {
            Some((open, close)) => serde_json::json!({
                "open": PosWire::from(open),
                "close": PosWire::from(close),
            }),
            None => serde_json::Value::Null,
        }
    }

    /// Undoes one step of the document's history, independent of the
    /// active keymap — the same session `u` (vim) or `Ctrl-Z` (VS Code)
    /// reach through their own keymap grammar, callable directly for a
    /// host's own Edit-menu/toolbar item with no key to synthesize — see
    /// `EditorWidget::undo`. Returns whether there was anything to undo.
    pub fn undo(&mut self) -> bool {
        let changed = self.widget.undo();
        self.discard_last_edits();
        changed
    }

    /// [`Self::undo`]'s counterpart — see `EditorWidget::redo`.
    pub fn redo(&mut self) -> bool {
        let changed = self.widget.redo();
        self.discard_last_edits();
        changed
    }

    /// Replaces every selection with one spanning the whole document —
    /// see `EditorWidget::select_all`.
    pub fn select_all(&mut self) {
        self.widget.select_all();
    }

    /// The primary selection's plain text, or `None` for a bare cursor —
    /// for a host's own Copy/Cut menu action to hand to its real system
    /// clipboard alongside [`Self::copy`]/[`Self::cut`] — see
    /// `EditorWidget::selected_text`.
    pub fn selected_text(&self) -> Option<String> {
        self.widget.selected_text().map(|(text, _)| text)
    }

    /// Marks the primary selection's text copied on the session's own
    /// in-process clipboard, mirroring what a keymap-driven `Ctrl-C`/`y`
    /// leaves there, so a later keymap-driven paste sees it. `false` (a
    /// no-op) for a bare cursor — see `EditorWidget::copy`.
    pub fn copy(&mut self) -> bool {
        self.widget.copy()
    }

    /// [`Self::copy`]'s text, then deletes it as one undo step. `false`
    /// (a no-op) under the same condition as [`Self::copy`] — see
    /// `EditorWidget::cut`.
    pub fn cut(&mut self) -> bool {
        let changed = self.widget.cut();
        self.discard_last_edits();
        changed
    }

    /// Inserts `text` at the primary cursor, replacing the primary
    /// selection first if there is one, as one undo step — the same
    /// shape a `ClipboardPaste` event feeds a focused editor through.
    /// Returns whether the document's text actually changed (`false` for
    /// empty `text`).
    pub fn paste(&mut self, text: String) -> bool {
        let revision_before = self.revision();
        self.widget.update(EditorInput::paste(text));
        self.discard_last_edits();
        self.revision() != revision_before
    }

    /// Drops the edits a direct (non-key) mutation left in the session's
    /// last-edits buffer, so the next [`Self::handle_event`] reports only
    /// the edits its own key made (and, if that mutation itself produced
    /// more edits than the buffer keeps, doesn't carry a stale overflow
    /// flag forward onto a later, unrelated key's [`HandleEventResult::edits_complete`]).
    fn discard_last_edits(&mut self) {
        let _ = self.take_last_edits();
        let _ = self.take_last_edits_overflowed();
    }

    /// The `quadraui::primitives::editor::Editor` descriptor for the
    /// session's current state, serialized straight off that struct — the
    /// same fields a binding's own `Editor()` hand-assembles into its own
    /// `editor` wire payload. The caller overwrites `id` with the real
    /// wire node id before handing it to the renderer.
    pub fn descriptor_json(&self) -> serde_json::Value {
        let descriptor = self.widget.descriptor(Rect::default());
        serde_json::to_value(descriptor).expect("Editor descriptor always serializes")
    }

    /// The document's [`Document::revision`] right now, or `0` if the
    /// session/view this handle was built with is somehow gone.
    fn revision(&self) -> u64 {
        doc_id_of(&self.widget)
            .and_then(|doc_id| self.widget.session().document(doc_id).map(|d| d.revision()))
            .unwrap_or(0)
    }

    /// Every [`Edit`] the session's view actually applied to the buffer
    /// since the last drain. Empty for a key that changed nothing, and
    /// for an undo/redo (see [`Self::revision`]'s own doc and this
    /// module's doc for why).
    ///
    /// Reads `self.widget.take_last_edits()` rather than
    /// `Document::take_pending_edits` directly: the session's own
    /// `Editor::finish_edit` already drains a document's pending-edits
    /// queue once per key (to re-map every other view open on it), so by
    /// the time [`EditorWidget::update`] returns, that queue is always
    /// empty — `Editor::last_edits` is the copy `finish_edit` keeps, and
    /// the widget drains that into its own buffer after every input to
    /// shift its decoration layers, so the widget is where it's read.
    fn take_last_edits(&mut self) -> Vec<Edit> {
        self.widget.take_last_edits()
    }

    /// Whether [`Self::take_last_edits`] is about to come back (or just
    /// came back) short — see [`HandleEventResult::edits_complete`].
    fn take_last_edits_overflowed(&mut self) -> bool {
        self.widget.take_last_edits_overflowed()
    }

    /// Feeds one app-level `UiEvent` (as a binding's own event handler,
    /// or a test harness, already shapes it — a JSON value mirroring
    /// `UiEvent`'s own tagged representation) into the session — a
    /// no-op reporting `consumed: false` for anything other than a
    /// `KeyPressed`/`CharTyped` or a resolved `UiEvent::Editor` pointer
    /// or wheel gesture (see this module's doc).
    ///
    /// `include_text`, when `true`, fetches [`Self::text`] into the
    /// result's `text` field — the whole-document payload every binding
    /// sent on every key before this module existed. `false` (the
    /// default a binding should use once nothing still depends on the
    /// old payload) never calls [`Self::text`] at all: a 100k-line
    /// document's full content never marshals across the language
    /// boundary just because the user typed one character. Either way,
    /// [`HandleEventResult::edits`]/[`HandleEventResult::version`] are
    /// always populated, letting a caller apply just the edits (or, for
    /// the rare undo/redo whose `edits` comes back empty, fetch
    /// [`Self::text`] itself on demand) instead.
    pub fn handle_event(
        &mut self,
        event: &serde_json::Value,
        include_text: bool,
    ) -> HandleEventResult {
        let Some(input) = input_for(&self.widget, event) else {
            return HandleEventResult::not_consumed();
        };
        let revision_before = self.revision();
        let mode_before = self.widget.mode_label().to_string();
        let selection_before = selection_json(&self.widget);

        let effects = self.widget.update(input);
        let host_commands = self.widget.take_host_commands();
        let edits = self.take_last_edits();
        let edits_complete = !self.take_last_edits_overflowed();

        let commands: Vec<CommandWire> = effects
            .into_iter()
            .filter_map(|effect| match effect {
                Effect::HostCommand(name, args) => Some(CommandWire { name, args }),
                _ => None,
            })
            .collect();
        let host_commands: Vec<CommandWire> = host_commands
            .into_iter()
            .map(|(name, args)| CommandWire { name, args })
            .collect();

        let version = self.revision();
        let text_changed = version != revision_before;
        let mode_after = self.widget.mode_label().to_string();
        let selection_after = selection_json(&self.widget);

        HandleEventResult {
            consumed: true,
            version,
            edits: edits.iter().map(EditWire::from).collect(),
            edits_complete,
            text_changed,
            text: include_text.then(|| self.widget.text()),
            selection_changed: selection_after != selection_before,
            selection: selection_after,
            mode_changed: mode_after != mode_before,
            mode: mode_after,
            commands,
            host_commands,
            message: self.widget.message().map(|m| m.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quadraui::event::Key;
    use quadraui::types::Modifiers;

    fn char_event(c: char) -> serde_json::Value {
        serde_json::to_value(UiEvent::CharTyped(c)).unwrap()
    }

    fn key_event(key: Key, modifiers: Modifiers) -> serde_json::Value {
        serde_json::to_value(UiEvent::KeyPressed {
            key,
            modifiers,
            repeat: false,
        })
        .unwrap()
    }

    /// `code_editor.py`/`codeEditor.ts`'s `CodeEditor()` re-call `set_language`
    /// on every render with whatever `language=` string the caller passes,
    /// which may be a different alias than the one a previous call used for
    /// the same canonical language (e.g. `"py"` then `"python"`, both
    /// `SyntaxLanguage::Python`). `set_language` must resolve both to the
    /// same language and treat the second call as a no-op — not rebuild a
    /// fresh `Syntax` (and reparse the whole document from scratch) every
    /// time. `Syntax::stats().full_parses` only increments on a from-scratch
    /// parse, never on a no-op, so it's the signal this test reads.
    #[cfg(feature = "syntax")]
    #[test]
    fn set_language_is_idempotent_across_aliases_for_the_same_language() {
        let mut handle = CodeEditorHandle::new("print(1)", None, None, None, true)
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
        let mut handle = CodeEditorHandle::new("one\ntwo", None, None, None, false).expect("valid");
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

    /// The whole point of the lean payload: typing a character never
    /// calls [`CodeEditorHandle::text`] (a full-document copy) unless the
    /// caller asks for it. `include_text: false` must leave `text: None`
    /// even though the key changed the buffer.
    #[test]
    fn typing_without_include_text_never_carries_the_full_document() {
        let mut handle = CodeEditorHandle::new("", Some("vscode"), None, None, true)
            .expect("valid keymap, no language");
        let result = handle.handle_event(&char_event('h'), false);
        assert!(result.consumed);
        assert!(result.text_changed);
        assert!(
            result.text.is_none(),
            "include_text: false must never populate text, even on a real edit"
        );
        assert_eq!(
            result.edits.len(),
            1,
            "the single char insert is reported as one edit"
        );
        match &result.edits[0] {
            EditWire::Insert { pos, text } => {
                assert_eq!(*pos, PosWire { line: 0, col: 0 });
                assert_eq!(text, "h");
            }
            other => panic!("expected an insert, got {other:?}"),
        }
        assert_eq!(result.version, 1, "the first edit bumps the revision to 1");
    }

    /// `include_text: true` keeps the old whole-document payload for a
    /// binding (or app) that still needs it.
    #[test]
    fn include_text_true_carries_the_full_document() {
        let mut handle = CodeEditorHandle::new("", Some("vscode"), None, None, true)
            .expect("valid keymap, no language");
        let result = handle.handle_event(&char_event('h'), true);
        assert_eq!(result.text.as_deref(), Some("h"));
    }

    /// Acceptance: typing in a 100k-line document must not marshal the
    /// full text on every keystroke. `include_text: false` (what a
    /// binding's own typing path should use) must leave `text: None` no
    /// matter how large the document is — this module never calls
    /// [`CodeEditorHandle::text`] (a full-document `String` copy) to
    /// learn whether anything changed, only [`Document::revision`], an
    /// O(1) check. (Whether the *rest* of a single keystroke's work
    /// scales with document size is a property of `EditorWidget::update`
    /// itself — `Editor::visible_rows`'s own doc already flags that a
    /// render path driving a very large document should cache its row
    /// plan rather than rebuild it every key; that cache is a separate
    /// concern from this module's wire payload, which this test alone
    /// covers.)
    #[test]
    fn typing_in_a_100k_line_document_never_carries_the_full_document() {
        let text = "x".repeat(40) + "\n";
        let text = text.repeat(100_000);
        let mut handle = CodeEditorHandle::new(&text, Some("vscode"), None, None, true)
            .expect("valid keymap, no language");

        let result = handle.handle_event(&char_event('y'), false);
        assert!(result.consumed);
        assert!(result.text_changed);
        assert!(
            result.text.is_none(),
            "include_text: false must never populate text, even in a 100k-line document"
        );
        assert_eq!(result.edits.len(), 1);
    }

    /// Undo restores a whole snapshot rather than replaying an edit, so
    /// [`Document::take_pending_edits`] alone would report no edits at
    /// all for it — `text_changed`/`version` must still reflect the
    /// change via [`Document::revision`], even though `edits` stays
    /// empty.
    #[test]
    fn undo_reports_text_changed_with_empty_edits() {
        let mut handle = CodeEditorHandle::new("", Some("vscode"), None, None, true)
            .expect("valid keymap, no language");
        handle.handle_event(&char_event('h'), false);
        let version_after_type = handle.revision();

        let undo = handle.handle_event(
            &key_event(
                Key::Char('z'),
                Modifiers {
                    ctrl: true,
                    ..Default::default()
                },
            ),
            false,
        );
        assert!(undo.consumed);
        assert!(
            undo.text_changed,
            "undo changed the document even though it produced no replayable edits"
        );
        assert!(
            undo.edits.is_empty(),
            "undo restores a snapshot, not a replayed edit"
        );
        assert_ne!(undo.version, version_after_type);
        assert_eq!(
            handle.text(),
            "",
            "the undo actually ran: fetching the full text on request confirms it"
        );
    }

    /// A focus/resize/etc. event `handle_event` has nothing to do with
    /// reports `consumed: false` and leaves every other field at its
    /// harmless default.
    #[test]
    fn non_key_event_is_not_consumed() {
        let mut handle = CodeEditorHandle::new("hi", None, None, None, true).expect("valid");
        let event = serde_json::json!({"type": "FocusGained"});
        let result = handle.handle_event(&event, true);
        assert!(!result.consumed);
        assert!(result.text.is_none());
        assert!(result.edits.is_empty());
    }

    /// A `UiEvent::Editor`'s own literal target id is never compared
    /// against anything inside `handle_event` — `widget` is built with
    /// the fixed internal [`CODE_EDITOR_HANDLE_ID`], never the real node
    /// id a binding's `CodeEditor()` painted it at, so a caller (a
    /// `Document` with more than one `CodeEditor` on screen) has to
    /// filter by id itself before calling `handle_event`, exactly like it
    /// already must for a `KeyPressed`, which carries no target at all —
    /// see `input_for`'s own doc. A press addressed to some other id
    /// still places this session's own cursor.
    #[test]
    fn editor_events_own_literal_target_id_is_not_checked() {
        let mut handle = CodeEditorHandle::new("hi", None, None, None, true).expect("valid");
        let event = serde_json::to_value(quadraui::event::UiEvent::Editor(
            quadraui::types::WidgetId::new("some-other-editor"),
            quadraui::EditorEvent::Pointer {
                hit: quadraui::EditorHit::BufferPos { line: 0, col: 1 },
                col: 1,
                kind: quadraui::interactive::PointerKind::Down(quadraui::event::MouseButton::Left),
                mods: Modifiers::default(),
            },
        ))
        .unwrap();
        let result = handle.handle_event(&event, true);
        assert!(result.consumed);
        assert_eq!(
            handle.selection(),
            serde_json::json!({
                "anchor": {"line": 0, "col": 1},
                "head": {"line": 0, "col": 1},
            })
        );
    }

    /// A left-button press on the text area places the cursor at the
    /// buffer position the generic native-leaf pointer routing already
    /// resolved — the same `UiEvent::Editor(id, EditorEvent::Pointer {
    /// hit: BufferPos, kind: Down(Left), .. })`
    /// `press_on_editor_text_dispatches_the_pointer_parity_event`
    /// (`engine.rs`) already proves the `"editor"` leaf's own routing
    /// produces for a `CodeEditor`-rendered leaf too.
    #[test]
    fn mouse_press_on_text_places_the_cursor() {
        let mut handle =
            CodeEditorHandle::new("hello\nworld", Some("vscode"), None, None, true).expect("valid");
        let event = serde_json::to_value(quadraui::event::UiEvent::Editor(
            quadraui::types::WidgetId::new(CODE_EDITOR_HANDLE_ID),
            quadraui::EditorEvent::Pointer {
                hit: quadraui::EditorHit::BufferPos { line: 1, col: 3 },
                col: 3,
                kind: quadraui::interactive::PointerKind::Down(quadraui::event::MouseButton::Left),
                mods: Modifiers::default(),
            },
        ))
        .unwrap();
        let result = handle.handle_event(&event, true);
        assert!(result.consumed);
        assert_eq!(
            handle.selection(),
            serde_json::json!({
                "anchor": {"line": 1, "col": 3},
                "head": {"line": 1, "col": 3},
            })
        );
    }

    /// A move while a text drag is already in progress (any `Move`, per
    /// [`EditorWidget::translate_input`]'s own `Pointer` arm) extends the
    /// selection from the anchor the initial press left, rather than
    /// replacing it — the drag leg of press/drag/double-click/wheel
    /// parity.
    #[test]
    fn mouse_drag_extends_the_selection_from_the_press() {
        let mut handle =
            CodeEditorHandle::new("hello world", Some("vscode"), None, None, true).expect("valid");
        let press = serde_json::to_value(quadraui::event::UiEvent::Editor(
            quadraui::types::WidgetId::new(CODE_EDITOR_HANDLE_ID),
            quadraui::EditorEvent::Pointer {
                hit: quadraui::EditorHit::BufferPos { line: 0, col: 0 },
                col: 0,
                kind: quadraui::interactive::PointerKind::Down(quadraui::event::MouseButton::Left),
                mods: Modifiers::default(),
            },
        ))
        .unwrap();
        handle.handle_event(&press, false);

        let mut drag = serde_json::to_value(quadraui::event::UiEvent::Editor(
            quadraui::types::WidgetId::new(CODE_EDITOR_HANDLE_ID),
            quadraui::EditorEvent::Pointer {
                hit: quadraui::EditorHit::BufferPos { line: 0, col: 5 },
                col: 5,
                kind: quadraui::interactive::PointerKind::Move,
                mods: Modifiers::default(),
            },
        ))
        .unwrap();
        // The generic native-leaf pointer routing's own drag-continuation
        // enrichment: a sibling top-level `"hit"` key alongside the
        // `Editor` tag, present on a real `MouseMoved`'s resolved
        // replacement event (unlike the press that started the drag).
        drag.as_object_mut().unwrap().insert(
            "hit".to_string(),
            serde_json::json!({"kind": "widget_body"}),
        );
        let result = handle.handle_event(&drag, false);
        assert!(result.consumed);
        assert_eq!(
            handle.selection(),
            serde_json::json!({
                "anchor": {"line": 0, "col": 0},
                "head": {"line": 0, "col": 5},
            })
        );
    }

    /// A double-click on a word selects it whole, the far edge of the
    /// run becoming the head — the double-click leg of press/drag/
    /// double-click/wheel parity.
    #[test]
    fn double_click_selects_the_word() {
        let mut handle =
            CodeEditorHandle::new("hello world", Some("vscode"), None, None, true).expect("valid");
        let event = serde_json::to_value(quadraui::event::UiEvent::Editor(
            quadraui::types::WidgetId::new(CODE_EDITOR_HANDLE_ID),
            quadraui::EditorEvent::Pointer {
                hit: quadraui::EditorHit::BufferPos { line: 0, col: 1 },
                col: 1,
                kind: quadraui::interactive::PointerKind::DoubleClick(
                    quadraui::event::MouseButton::Left,
                ),
                mods: Modifiers::default(),
            },
        ))
        .unwrap();
        let result = handle.handle_event(&event, true);
        assert!(result.consumed);
        assert_eq!(
            handle.selection(),
            serde_json::json!({
                "anchor": {"line": 0, "col": 0},
                "head": {"line": 0, "col": 5},
            })
        );
    }

    /// A wheel gesture over the editor scrolls it without moving the
    /// cursor or selection — the wheel leg of press/drag/double-click/
    /// wheel parity. Scrolling past the document's own end just clamps,
    /// so this only asserts the event was consumed and the selection
    /// stayed put.
    #[test]
    fn wheel_scroll_is_consumed_and_leaves_the_selection_untouched() {
        let mut handle = CodeEditorHandle::new("one\ntwo\nthree", Some("vscode"), None, None, true)
            .expect("valid");
        let selection_before = handle.selection();
        let event = serde_json::to_value(quadraui::event::UiEvent::Editor(
            quadraui::types::WidgetId::new(CODE_EDITOR_HANDLE_ID),
            quadraui::EditorEvent::Wheel {
                dx: 0.0,
                dy: -1.0,
                mods: Modifiers::default(),
            },
        ))
        .unwrap();
        let result = handle.handle_event(&event, true);
        assert!(result.consumed);
        assert_eq!(handle.selection(), selection_before);
    }

    /// The Edit-menu methods mutate the document directly, with no key:
    /// select-all + paste + undo + redo round-trip, and a later
    /// `handle_event` reports only the edits its own key made, not
    /// leftovers from those direct mutations. `copy`/`cut` stay out of
    /// this test because outside `quadraui`'s own test build they write
    /// the real OS clipboard.
    #[test]
    fn edit_menu_methods_round_trip_and_leave_no_stale_edits() {
        let mut handle =
            CodeEditorHandle::new("hello", Some("vscode"), None, None, true).expect("valid");
        assert_eq!(handle.selected_text(), None);

        handle.select_all();
        assert_eq!(handle.selected_text().as_deref(), Some("hello"));
        assert!(
            handle.paste("world".to_string()),
            "paste replaces the selection"
        );
        assert_eq!(handle.text(), "world");
        assert!(!handle.paste(String::new()), "empty paste changes nothing");

        assert!(handle.undo());
        assert_eq!(handle.text(), "hello");
        assert!(handle.redo());
        assert_eq!(handle.text(), "world");

        let typed = handle.handle_event(&char_event('!'), false);
        assert!(typed.text_changed);
        assert_eq!(
            typed.edits.len(),
            1,
            "only the typed key's own edit, none from the direct mutations"
        );
        assert_eq!(handle.text().len(), "world!".len());
    }

    /// `set_text` replaces the whole buffer as one whole-document
    /// delete-then-insert, exactly like a direct Edit-menu mutation — the
    /// next [`CodeEditorHandle::handle_event`] must report only its own
    /// key's edit, not `set_text`'s leftovers ahead of it. A caller
    /// replaying `edits` incrementally would otherwise see the entire
    /// previous document's text shipped across the wire on the very next
    /// keystroke, defeating the lean-edits payload for exactly the large
    /// document it is meant to protect.
    #[test]
    fn set_text_leaves_no_stale_edits_for_the_next_handle_event() {
        let mut handle =
            CodeEditorHandle::new("hello", Some("vscode"), None, None, true).expect("valid");

        handle.set_text("a brand new document");
        assert_eq!(handle.text(), "a brand new document");

        let typed = handle.handle_event(&char_event('!'), false);
        assert!(typed.consumed);
        assert!(typed.text_changed);
        assert_eq!(
            typed.edits.len(),
            1,
            "only the typed key's own edit, none left over from set_text's whole-document replace"
        );
        match &typed.edits[0] {
            EditWire::Insert { text, .. } => assert_eq!(text, "!"),
            other => panic!("expected the typed insert, got {other:?}"),
        }
    }

    /// `quadraui_editor::Editor::last_edits`'s own cap (`MAX_LAST_EDITS`,
    /// private to that crate — `4096` as of this writing) drops the
    /// oldest un-drained edit once more than that many pile up between
    /// two [`CodeEditorHandle::handle_event`] calls. `edits_complete`
    /// must report that loss: a caller applying `edits` incrementally
    /// needs to know its mirror of the document is now wrong rather than
    /// silently missing the session's oldest edits.
    #[test]
    fn handle_event_reports_edits_complete_false_after_an_overflow() {
        let mut handle =
            CodeEditorHandle::new("", Some("vscode"), None, None, true).expect("valid");

        // One key producing more single-char edits than the session's
        // buffer keeps, with no drain in between -- the same shape a
        // multi-cursor operation or a `:%s/…/…/g` across a very large
        // document would, just driven directly here instead.
        for _ in 0..4100 {
            handle
                .widget
                .update(EditorInput::key(Key::Char('x'), Modifiers::default()));
        }

        let result = handle.handle_event(&char_event('!'), false);
        assert!(result.consumed);
        assert!(
            !result.edits_complete,
            "more single-char edits piled up than the session's last-edits buffer keeps"
        );
    }

    /// `wrap`/`set_wrap` round-trip through the session's view — off by
    /// default, flips when set.
    #[test]
    fn wrap_defaults_off_and_set_wrap_flips_it() {
        let mut handle = CodeEditorHandle::new("a long line", None, None, None, true)
            .expect("valid keymap, no language");
        assert!(!handle.wrap(), "wrap is off by default");
        handle.set_wrap(true);
        assert!(handle.wrap());
        handle.set_wrap(false);
        assert!(!handle.wrap());
    }

    /// `close_fold`/`open_fold`/`fold_at` round-trip a fold region, and
    /// `open_all_folds` clears every closed region at once.
    #[test]
    fn fold_lifecycle_round_trips_through_close_open_and_fold_at() {
        let mut handle = CodeEditorHandle::new("a\nb\nc\nd\ne", None, None, None, true)
            .expect("valid keymap, no language");
        assert_eq!(handle.fold_at(1), serde_json::Value::Null);

        handle.close_fold(1, 3);
        assert_eq!(handle.fold_at(1), serde_json::json!({"start": 1, "end": 3}));
        assert_eq!(
            handle.fold_at(2),
            serde_json::Value::Null,
            "only the header reports a fold"
        );

        handle.open_fold(1);
        assert_eq!(handle.fold_at(1), serde_json::Value::Null);

        // The definition survives the reopen, so a bare `close_fold` call
        // with the same bounds recloses the identical region.
        handle.close_fold(1, 3);
        handle.close_fold(0, 4);
        handle.open_all_folds();
        assert_eq!(handle.fold_at(1), serde_json::Value::Null);
        assert_eq!(handle.fold_at(0), serde_json::Value::Null);
    }

    /// `define_fold` records a region without closing it; `toggle_fold`
    /// (vim's `za`) then closes it on the first call and reopens it on
    /// the second, matching `quadraui_editor::View::toggle_fold`.
    #[test]
    fn toggle_fold_closes_a_defined_region_then_reopens_it() {
        let mut handle = CodeEditorHandle::new("a\nb\nc\nd\ne", None, None, None, true)
            .expect("valid keymap, no language");
        handle.define_fold(1, 3);
        assert_eq!(
            handle.fold_at(1),
            serde_json::Value::Null,
            "defined, not yet closed"
        );

        assert!(handle.toggle_fold(1));
        assert_eq!(handle.fold_at(1), serde_json::json!({"start": 1, "end": 3}));

        assert!(handle.toggle_fold(1));
        assert_eq!(handle.fold_at(1), serde_json::Value::Null);
    }

    /// `toggle_fold` with nothing defined falls back to an indent-derived
    /// range — the same fallback `quadraui_editor::View::toggle_fold`
    /// documents for vim's `za` with no fold under the cursor yet.
    #[test]
    fn toggle_fold_with_nothing_defined_detects_an_indent_derived_range() {
        let mut handle = CodeEditorHandle::new(
            "fn main() {\n    let x = 1;\n    let y = 2;\n}\nafter",
            None,
            None,
            None,
            true,
        )
        .expect("valid keymap, no language");
        assert!(handle.toggle_fold(0));
        assert_eq!(handle.fold_at(0), serde_json::json!({"start": 0, "end": 2}));
    }

    /// `set_diagnostic`/`remove_diagnostic`/`clear_diagnostics` round-trip
    /// through `diagnostics()`, and the same entry paints through
    /// `descriptor_json`'s per-line `diagnostics` field — the two must
    /// agree, since both read the same `Decorations::diagnostics` layer.
    #[test]
    fn diagnostic_lifecycle_round_trips_and_paints_through_the_descriptor() {
        let mut handle = CodeEditorHandle::new("one\ntwo\nthree", None, None, None, true)
            .expect("valid keymap, no language");
        assert!(handle.diagnostics().is_empty());

        let id = handle
            .set_diagnostic(1, 0, 1, 3, "error", "boom".to_string())
            .expect("error is a known severity");
        let diags = handle.diagnostics();
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].id, id);
        assert_eq!(diags[0].start, PosWire { line: 1, col: 0 });
        assert_eq!(diags[0].end, PosWire { line: 1, col: 3 });
        assert_eq!(diags[0].severity, "error");
        assert_eq!(diags[0].message, "boom");

        let descriptor = handle.widget.descriptor(Rect::default());
        assert_eq!(descriptor.lines[1].diagnostics.len(), 1);
        assert_eq!(descriptor.lines[1].diagnostics[0].message, "boom");

        assert!(handle.remove_diagnostic(id));
        assert!(!handle.remove_diagnostic(id), "already removed");
        assert!(handle.diagnostics().is_empty());

        handle
            .set_diagnostic(0, 0, 0, 1, "warning", "again".to_string())
            .unwrap();
        handle.clear_diagnostics();
        assert!(handle.diagnostics().is_empty());
    }

    /// An unknown `severity` string is rejected rather than silently
    /// coerced to some default.
    #[test]
    fn set_diagnostic_rejects_an_unknown_severity() {
        let mut handle = CodeEditorHandle::new("one", None, None, None, true).expect("valid");
        let err = handle
            .set_diagnostic(0, 0, 0, 1, "catastrophic", "oops".to_string())
            .unwrap_err();
        assert_eq!(
            err,
            CodeEditorError::InvalidDiagnosticSeverity("catastrophic".to_string())
        );
    }

    /// A diagnostic anchored to a line shifts with a real edit that
    /// pushes its line down — the same `Decorations`-layer behaviour
    /// every other decoration layer already gets for free
    /// (`EditorWidget::update` drains the session's edits into
    /// `sync_decorations` on every call), now reachable from the binding
    /// surface.
    #[test]
    fn diagnostic_shifts_with_a_real_edit_above_it() {
        let mut handle = CodeEditorHandle::new("one\ntwo\nthree", Some("vscode"), None, None, true)
            .expect("valid");
        let id = handle
            .set_diagnostic(2, 0, 2, 5, "error", "on three".to_string())
            .unwrap();

        // The cursor starts at (0, 0); pasting a new line there pushes
        // every line below it down by one.
        assert!(handle.paste("zero\n".to_string()));
        let diags = handle.diagnostics();
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].id, id);
        assert_eq!(
            diags[0].start.line, 3,
            "the diagnostic's line shifted down with the insert above it"
        );
    }

    /// `set_annotation`/`remove_annotation`/`clear_annotations` round-trip
    /// through `annotations()`, and the same entry paints as the line's
    /// `annotation_runs` in `descriptor_json`.
    #[test]
    fn annotation_lifecycle_round_trips_and_paints_through_the_descriptor() {
        let mut handle = CodeEditorHandle::new("one\ntwo", None, None, None, true)
            .expect("valid keymap, no language");
        assert!(handle.annotations().is_empty());

        let id = handle.set_annotation(0, "// blame: alice".to_string());
        let annotations = handle.annotations();
        assert_eq!(annotations.len(), 1);
        assert_eq!(annotations[0].id, id);
        assert_eq!(annotations[0].line, 0);
        assert_eq!(annotations[0].text, "// blame: alice");

        let descriptor = handle.widget.descriptor(Rect::default());
        assert_eq!(descriptor.lines[0].annotation_runs.len(), 1);
        assert_eq!(
            descriptor.lines[0].annotation_runs[0].text,
            "// blame: alice"
        );
        assert!(descriptor.lines[1].annotation_runs.is_empty());

        assert!(handle.remove_annotation(id));
        assert!(handle.annotations().is_empty());

        handle.set_annotation(1, "second".to_string());
        handle.clear_annotations();
        assert!(handle.annotations().is_empty());
    }

    /// Calling `set_annotation` twice on the *same* line replaces the
    /// earlier entry instead of accumulating a second one on top of it.
    #[test]
    fn set_annotation_on_the_same_line_twice_replaces_rather_than_accumulates() {
        let mut handle = CodeEditorHandle::new("one\ntwo", None, None, None, true)
            .expect("valid keymap, no language");

        let first = handle.set_annotation(0, "// blame: alice".to_string());
        let second = handle.set_annotation(0, "// blame: bob".to_string());
        assert_ne!(
            first, second,
            "a fresh id is still minted for the new entry"
        );

        let annotations = handle.annotations();
        assert_eq!(
            annotations.len(),
            1,
            "re-annotating a line must replace, not accumulate"
        );
        assert_eq!(annotations[0].id, second);
        assert_eq!(annotations[0].line, 0);
        assert_eq!(annotations[0].text, "// blame: bob");

        let descriptor = handle.widget.descriptor(Rect::default());
        assert_eq!(descriptor.lines[0].annotation_runs.len(), 1);
        assert_eq!(descriptor.lines[0].annotation_runs[0].text, "// blame: bob");
    }

    /// `indent_width`/`set_indent_width` round-trip, and a non-zero width
    /// makes `descriptor_json`'s per-line `indent_guides` non-empty for a
    /// doubly-indented line.
    #[test]
    fn indent_width_round_trips_and_drives_the_descriptors_indent_guides() {
        let mut handle =
            CodeEditorHandle::new("fn main() {\n        let x = 1;\n}", None, None, None, true)
                .expect("valid keymap, no language");
        assert_eq!(handle.indent_width(), 0, "no guides by default");
        let before = handle.widget.descriptor(Rect::default());
        assert!(before.lines[1].indent_guides.is_empty());

        handle.set_indent_width(4);
        assert_eq!(handle.indent_width(), 4);
        let after = handle.widget.descriptor(Rect::default());
        assert_eq!(after.lines[1].indent_guides, vec![4]);
    }

    /// `bracket_match` reports the pair the primary cursor sits on, in
    /// buffer coordinates, and `Value::Null` once the cursor moves off
    /// any bracket.
    #[test]
    fn bracket_match_reports_the_pair_under_the_cursor() {
        let mut handle =
            CodeEditorHandle::new("fn main() {}", Some("vscode"), None, None, true).expect("valid");
        assert_eq!(handle.bracket_match(), serde_json::Value::Null);

        let press = serde_json::to_value(quadraui::event::UiEvent::Editor(
            quadraui::types::WidgetId::new(CODE_EDITOR_HANDLE_ID),
            quadraui::EditorEvent::Pointer {
                hit: quadraui::EditorHit::BufferPos { line: 0, col: 10 },
                col: 10,
                kind: quadraui::interactive::PointerKind::Down(quadraui::event::MouseButton::Left),
                mods: Modifiers::default(),
            },
        ))
        .unwrap();
        handle.handle_event(&press, false);
        assert_eq!(
            handle.bracket_match(),
            serde_json::json!({
                "open": {"line": 0, "col": 10},
                "close": {"line": 0, "col": 11},
            })
        );
    }
}
