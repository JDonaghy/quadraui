# `CodeEditor` binding parity: Rust `EditorWidget` → Python → Node

One row per `quadraui::app::EditorWidget` capability `quadraui-binding-core`'s
`CodeEditorHandle` exposes, and the Python (`quadraui.app.code_editor.Document`)
and Node (`@quadraui/node/app`'s `codeEditor.ts` `Document`) name for it.
`quadraui-binding-core/tests/fixtures/code_editor_handle_event_cases.json`
holds the event-level cases both bindings' test suites run against the
shared `CodeEditorHandle::handle_event` implementation; this table is the
method-level counterpart.

Checked by `test_code_editor_binding_parity_table_names_a_real_method_in_both_bindings`
(`quadraui-py/tests/test_app_code_editor.py`) and `CodeEditor binding parity table
names a real method in both bindings` (`quadraui-node/tests/app_code_editor_node.test.ts`):
each parses this file's table and asserts the named Python/Node method exists
on `Document`, so a row can't drift from the bindings it describes. The
reverse check (`test_every_public_document_method_has_a_parity_table_row` /
`every public Document method has a CodeEditor binding parity table row`)
asserts every public `Document` method is named in its column, so a
capability can't reach a binding without a row here.

Add a row here, in the same PR, whenever a new `EditorWidget` capability
reaches both bindings — one row per capability, not per PR; a PR that adds
a capability to only one of the two backends lists it for that column and
leaves the other `—` until its own PR lands (see each repo issue's own
`## Files` for which capability is whose to add).

| `EditorWidget` capability | Python (`Document`) | Node (`Document`) |
|---|---|---|
| Construct a session on `text`, with a `keymap`/`undo` backend | `Document()` | `new Document()` |
| Get/replace the whole document text | `get_text` / `set_text` | `getText` / `setText` |
| Read the primary selection / cursor offset | `get_selection` / `get_cursor_offset` | `getSelection` / `getCursorOffset` |
| Read the keymap's current mode label | `get_mode_label` | `getModeLabel` |
| Read/swap the active keymap | `get_keymap_name` / `CodeEditor(keymap=)` | `getKeymapName` / `CodeEditor({keymap})` |
| Undo / redo one step | `undo` / `redo` | `undo` / `redo` |
| Select the whole document | `select_all` | `selectAll` |
| Read the primary selection's text, for the host's own system clipboard | `selected_text` | `selectedText` |
| Copy / cut / paste through the session's own clipboard | `copy` / `cut` / `paste` | `copy` / `cut` / `paste` |
| Inform the session of the real rendered viewport size | `set_viewport_size` | `setViewportSize` |
| Read which undo backend the document uses | `get_undo_kind` | `getUndoKind` |
| Read/attach/detach tree-sitter highlighting | `get_language` / `set_language` / `CodeEditor(language=)` | `getLanguage` / `setLanguage` / `CodeEditor({language})` |
| Read/show/hide the line-number gutter | `get_line_numbers` / `set_line_numbers` / `CodeEditor(line_numbers=)` | `getLineNumbers` / `setLineNumbers` / `CodeEditor({lineNumbers})` |
| Feed a `KeyPressed`/`CharTyped` key into the session | `handle_key` | `handleKey` |
| Feed a mouse press, drag, double-click or wheel scroll (`EditorWidget::translate_input`, via the generic native-leaf pointer routing's own `Editor`-tagged event) into the session | `handle_key` | `handleKey` |
| Read/toggle whether long lines wrap at the viewport edge | `get_wrap` / `set_wrap` / `CodeEditor(wrap=)` | `getWrap` / `setWrap` / `CodeEditor({wrap})` |
| Define, close, open, or open every fold region | `define_fold` / `close_fold` / `open_fold` / `open_all_folds` | `defineFold` / `closeFold` / `openFold` / `openAllFolds` |
| Read the closed fold at a line, or toggle it like vim's `za` | `fold_at` / `toggle_fold` | `foldAt` / `toggleFold` |
| Read/set the indent-guide column width | `get_indent_width` / `set_indent_width` / `CodeEditor(indent_width=)` | `getIndentWidth` / `setIndentWidth` / `CodeEditor({indentWidth})` |
| Add, remove, clear or list diagnostics anchored to the buffer | `set_diagnostic` / `remove_diagnostic` / `clear_diagnostics` / `get_diagnostics` | `setDiagnostic` / `removeDiagnostic` / `clearDiagnostics` / `getDiagnostics` |
| Set, remove, clear or list a line's inline annotation (virtual text — `EditorLine::annotation_runs`) | `set_annotation` / `remove_annotation` / `clear_annotations` / `get_annotations` | `setAnnotation` / `removeAnnotation` / `clearAnnotations` / `getAnnotations` |
| Read the `()`/`[]`/`{}` pair the primary cursor sits on | `get_bracket_match` | `getBracketMatch` |
| Open/cancel the `:`/`/`/`?` prompt with no key to synthesize, and read its own kind/typed-so-far text/cursor | `open_search` / `cancel_prompt` / `get_prompt_kind` / `get_prompt_input` / `get_prompt_cursor` | `openSearch` / `cancelPrompt` / `getPromptKind` / `getPromptInput` / `getPromptCursor` |
| Open a second view on the same document (`EditorWidget::shared_session` → `EditorWidget::from_shared_session`), and test whether two share one | `share` / `shares_document_with` | `share` / `sharesDocumentWith` |
| Read/set read-only mode (`EditorWidget::read_only` / `EditorWidget::set_read_only`) | `get_read_only` / `set_read_only` / `CodeEditor(read_only=)` | `getReadOnly` / `setReadOnly` / `CodeEditor({readOnly})` |
| Replace a character range as one undo step, and find the identifier prefix before the cursor (`EditorWidget::replace_range` / `EditorWidget::word_at_cursor`) | `replace_range` / `word_at_cursor` | `replaceRange` / `wordAtCursor` |
