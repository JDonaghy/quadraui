"""`CodeEditor`/`Document` -- the L4 app-layer wrapper around
`quadraui::app::EditorWidget` (the real vim/VS Code keymap engine, undo,
and the built-in `:`/`/`/`?` command line), so a typed-in buffer with a
real editing engine is "any app, few lines" the way `TextField` already
is. `Document` owns the native session (`quadraui.CodeEditorHandle`);
`CodeEditor(doc, ...)` renders its current state through the exact same
`"editor"` wire dict shape `quadraui.wire`'s `Editor` `TypedDict`
describes (see `CodeEditorHandle`'s own Rust doc) and re-points `doc`'s
callbacks at this frame's keyword arguments every render, MVU-style.

**This sits *beside* a display-only `Editor()` builder, not in place of
one** -- this package's own `quadraui.app.nodes` has no such builder yet
(only the Node binding's `Editor()` does, as of this module landing), but
the design decision is the same either way: a future low-level, read-mostly
`Editor()` here would stay the right tool for an app that owns its own
buffer and re-renders the viewport by hand (a diff pane, a log tail).
`CodeEditor` is the higher-level, host-owning widget for an app that just
wants a real editing session with a few lines: it owns the
`quadraui::app::EditorWidget` session server-side (vim/VS Code modes,
undo, the command line) and exposes semantic events instead of raw keys.

**Keyboard input still needs one line of app wiring.** The native
`quadraui::Editor` primitive this renders through leaves every key
unconsumed by design -- there is no per-node "while focused" key channel
in this framework, only the app-level `on_event` escape hatch
`quadraui.app.App` already documents for a widget-less keyboard-driven
app. `Document.handle_key(event)` packages that recipe: an app forwards
its own `on_event` to it (gated on focus, via `app._focused_id`) and gets
every semantic event (`on_change`, `on_selection_change`,
`on_mode_changed`, `on_command`, `on_host_command`) back through whichever
`CodeEditor(doc, ...)` call rendered the current frame.

**Mouse press/drag/double-click and wheel scroll reach `handle_key` too**
(the name predates them; it still covers every input this widget takes).
The `"editor"` wire leaf `CodeEditor` renders is the exact shape a plain
`Editor()` leaf would be, so this binding's own generic native-leaf
pointer routing already resolves a press, drag, double-click or wheel
gesture into an `Editor`-tagged event before `handle_key` ever sees it --
the same `app._focused_id == id` gate already in place for keys covers
these too, with no extra wiring: clicking a different widget moves focus
there (`FocusChanged`, dispatched ahead of the click's own event) before
the click itself arrives, so the gate already reads `False` for a click
that lands elsewhere, and `True` for one that lands here. See
`CodeEditorHandle`'s own Rust doc for the shared translation both legs
go through.
"""

from __future__ import annotations

from typing import TYPE_CHECKING, Any, Callable, Dict, List, Literal, Optional, Tuple

from .nodes import Node

if TYPE_CHECKING:
    from quadraui import CodeEditorHandle

Keymap = Literal["vim", "vscode"]
UndoKind = Literal["linear", "tree"]


class Document:
    """A `CodeEditor`'s editing session: owns the native
    `quadraui::app::EditorWidget` (`CodeEditorHandle`), a real vim/VS Code
    engine with undo and the built-in `:`/`/`/`?` command line. Construct
    one outside the render loop (it is the host-owned state a
    `CodeEditor(doc, ...)` call renders, not something rebuilt every
    frame) and pass it to every `CodeEditor` call that shows it.

    `undo` picks the document's undo backend, fixed for the session's
    lifetime: `"linear"` (the default -- `u`/`<C-r>` only, the same cost
    as every other editor's undo) or `"tree"` (every branch stays
    reachable, including one a later edit abandons, at the cost of one
    extra full-buffer snapshot per abandoned branch kept alive; see
    `get_undo_kind`).

    `line_numbers` shows (the default) or hides the line-number gutter;
    change it later with `set_line_numbers` or `CodeEditor(line_numbers=)`.
    """

    def __init__(
        self,
        text: str,
        keymap: Keymap = "vim",
        language: Optional[str] = None,
        undo: UndoKind = "linear",
        line_numbers: bool = True,
    ) -> None:
        from quadraui import CodeEditorHandle  # local import: avoids a cycle with quadraui/__init__.py

        self._init_from_handle(CodeEditorHandle(text, keymap, language, undo, line_numbers))

    def _init_from_handle(self, handle: "CodeEditorHandle") -> None:
        self._handle = handle
        self._on_change: Optional[Callable[[str], None]] = None
        self._on_selection_change: Optional[Callable[[Dict[str, Any]], None]] = None
        self._on_mode_changed: Optional[Callable[[str], None]] = None
        self._on_command: Optional[Callable[[str, List[str]], None]] = None
        self._on_host_command: Optional[Callable[[str, List[str]], None]] = None

    def share(self) -> "Document":
        """A second `Document` on this one's own buffer -- e.g. a split
        pane or a read-only preview beside the main editor. It has its
        own cursor, selections, folds, mode, read-only flag, diagnostics,
        annotations and `CodeEditor(...)` callbacks, but edits land in the
        same text and the same undo history: whatever either one types
        is visible through the other immediately. It starts with a fresh
        keymap of the same name as this one's, this one's line-number
        setting, and writable."""
        shared = Document.__new__(Document)
        shared._init_from_handle(self._handle.share_document())
        return shared

    def shares_document_with(self, other: "Document") -> bool:
        """Whether `other` edits the same buffer as this `Document` --
        `True` for every `share()` made from it (or from one of those),
        `False` for an independently constructed one even with the same
        text."""
        return self._handle.shares_document_with(other._handle)

    def get_read_only(self) -> bool:
        """Whether this `Document` refuses edits -- see `set_read_only`."""
        return self._handle.read_only()

    def set_read_only(self, read_only: bool) -> None:
        """Turns read-only mode on or off. While on, typed keys, the `:`
        command line, `cut`, `paste`, `undo` and `redo` leave the text
        unchanged (the session message says why, and `on_change` doesn't
        fire); navigation, selection, search and `copy` keep working, and
        `set_text` still replaces the text -- loading new content into a
        viewer is not the user editing it. Per `Document`: a `share()`
        sibling keeps its own setting. See `CodeEditor`'s own
        `read_only=` kwarg for the declarative form."""
        self._handle.set_read_only(read_only)

    def get_text(self) -> str:
        """The document's whole text."""
        return self._handle.text()

    def set_text(self, text: str) -> None:
        """Replaces the whole document's text in one undo step."""
        self._handle.set_text(text)

    def get_selection(self) -> Dict[str, Any]:
        """The primary selection (a collapsed one is just a cursor):
        `{"anchor": {"line", "col"}, "head": {"line", "col"}}`."""
        selection: Dict[str, Any] = self._handle.selection()
        return selection

    def get_cursor_offset(self) -> int:
        """The primary cursor's character offset from the start of the document."""
        return self._handle.cursor_offset()

    def get_mode_label(self) -> str:
        """The keymap's current mode label (`"Normal"`, `"Insert"`,
        `"Command"` while the built-in `:` line is open, …)."""
        return self._handle.mode_label()

    def get_keymap_name(self) -> str:
        """The active keymap's name: `"vim"` or `"vscode"`."""
        return self._handle.keymap_name()

    def get_prompt_kind(self) -> Optional[str]:
        """Which prompt is open right now, if any: `"command"` for the
        built-in `:` line, `"search_forward"`/`"search_backward"` for
        `/`/`?` -- or `None` when none is open. `open_search`/`cancel_prompt`
        themselves track this transient state under either keymap, since
        `EditorWidget` never gates them on one -- but only the vim
        keymap's own grammar actually runs a submitted search or command
        line (see `open_search`'s own doc)."""
        return self._handle.prompt_kind()

    def get_prompt_input(self) -> Optional[str]:
        """The text typed into the open prompt so far, without its
        leading `:`/`/`/`?` glyph -- `None` when no prompt is open."""
        return self._handle.prompt_input()

    def get_prompt_cursor(self) -> Optional[int]:
        """The open prompt's own cursor, as a byte offset into
        `get_prompt_input`'s result -- `None` when no prompt is open."""
        return self._handle.prompt_cursor()

    def open_search(self, forward: bool) -> None:
        """Opens the built-in search prompt with no key to synthesize --
        `forward=True` for `/`, `False` for `?` -- for a host's own Find/
        Find Previous menu item or toolbar button, instead of
        synthesizing the trigger key. A later `handle_key` call feeding
        the typed pattern and an Enter key submits it exactly as a raw
        `/`/`?` keystroke would: only the active vim keymap's own search
        grammar runs the match jump (`vscode`'s has none, so the prompt
        still opens and tracks typed text, but Enter is a no-op)."""
        self._handle.open_search(forward)

    def cancel_prompt(self) -> None:
        """Closes whichever prompt is open without acting on it, the same
        as the user pressing Escape while typing one -- for a host's own
        Cancel affordance with no key to synthesize."""
        self._handle.cancel_prompt()

    def get_language(self) -> Optional[str]:
        """The LSP-style id (`"rust"`, `"sql"`, …) of the language
        currently highlighted, or `None` if none is attached."""
        return self._handle.language()

    def get_undo_kind(self) -> str:
        """Which undo backend this session's document uses: `"linear"`
        (`u`/`<C-r>` only -- a fresh edit after an undo discards whatever
        was undone) or `"tree"` (every branch stays reachable, including
        one a new edit abandons, via `:earlier`/`:later`'s step-count
        form in the built-in `:` command line) -- set once, at
        construction, via `undo=`."""
        return self._handle.undo_kind() or "linear"

    def get_line_numbers(self) -> bool:
        """Whether the line-number gutter is shown."""
        return self._handle.line_numbers()

    def set_line_numbers(self, line_numbers: bool) -> None:
        """Shows or hides the line-number gutter; the next render
        reflects it."""
        self._handle.set_line_numbers(line_numbers)

    def set_language(self, language: Optional[str]) -> None:
        """Attaches tree-sitter highlighting for `language` (an LSP-style
        id like `"rust"`, or a markdown fence name like `"py"`/`"js"`) --
        for a host switching to a different file. `None` detaches
        highlighting entirely. Raises `ValueError` for a language this
        build has no grammar compiled in for."""
        self._handle.set_language(language)

    def set_viewport_size(self, rows: int, cols: int) -> None:
        """Informs the session of the real rendered viewport size, in
        cells. Optional: scroll-to-cursor behaves reasonably without it
        (a 200-line floor keeps the next render painting a full first
        frame), this just sharpens it once the host knows its own
        layout -- see `CodeEditor`'s own `size=` kwarg for the
        declarative, re-render-to-update form of this."""
        self._handle.set_viewport_size(rows, cols)

    def get_wrap(self) -> bool:
        """Whether the view wraps long lines at the viewport edge instead
        of scrolling horizontally. `False` until `set_wrap(True)` --
        see `CodeEditor`'s own `wrap=` kwarg for the declarative form."""
        return self._handle.wrap()

    def set_wrap(self, wrap: bool) -> None:
        """Turns line wrap on or off; the next render reflects it."""
        self._handle.set_wrap(wrap)

    def define_fold(self, start: int, end: int) -> None:
        """Records `start..=end` as a fold region without opening or
        closing it -- a later `close_fold`/`toggle_fold` call with the
        same bounds recloses exactly this region."""
        self._handle.define_fold(start, end)

    def close_fold(self, start: int, end: int) -> None:
        """Closes the fold spanning `start..=end`, hiding lines
        `start+1..=end` under the always-visible header line `start`."""
        self._handle.close_fold(start, end)

    def open_fold(self, start: int) -> None:
        """Opens (reveals) the fold whose header is `start`, keeping its
        definition for a later `close_fold`/`toggle_fold` to reclose the
        exact same span."""
        self._handle.open_fold(start)

    def open_all_folds(self) -> None:
        """Opens every fold in the view, keeping every definition."""
        self._handle.open_all_folds()

    def fold_at(self, line: int) -> Optional[Dict[str, int]]:
        """`{"start", "end"}` for the closed fold whose header is
        `line`, or `None` if `line` isn't a fold header right now."""
        region: Optional[Dict[str, int]] = self._handle.fold_at(line)
        return region

    def toggle_fold(self, line: int) -> bool:
        """Toggles the fold at `line`, like vim's `za`: opens the
        closed fold around `line` if there is one; otherwise closes the
        innermost fold already defined there, or -- when nothing is
        defined yet -- an indent-derived range detected around `line`.
        Returns whether the view's fold state changed."""
        return self._handle.toggle_fold(line)

    def get_indent_width(self) -> int:
        """The column width the per-line indent guides a render reads
        off the descriptor draw a rule at every multiple of -- `0` (the
        default) draws none -- see `CodeEditor`'s own `indent_width=`
        kwarg for the declarative form."""
        return self._handle.indent_width()

    def set_indent_width(self, indent_width: int) -> None:
        """Sets `get_indent_width`; the next render reflects it."""
        self._handle.set_indent_width(indent_width)

    def set_diagnostic(
        self, start_line: int, start_col: int, end_line: int, end_col: int, severity: str, message: str
    ) -> int:
        """Adds a diagnostic over the buffer span `start_line:start_col`
        .. `end_line:end_col` -- painted as that span's squiggle and the
        worst-severity glyph in the line-number gutter on the next
        render, and shifted (or dropped once its own text is deleted)
        with every later edit. `severity` is one of `"error"`/
        `"warning"`/`"information"`/`"hint"` (LSP's own four, worst
        first); raises `ValueError` for any other string. Returns the id
        a later `remove_diagnostic` takes it back out with."""
        diagnostic_id: int = self._handle.set_diagnostic(start_line, start_col, end_line, end_col, severity, message)
        return diagnostic_id

    def remove_diagnostic(self, diagnostic_id: int) -> bool:
        """Removes the diagnostic `set_diagnostic` returned `diagnostic_id`
        for. Returns whether it was still there to remove."""
        return self._handle.remove_diagnostic(diagnostic_id)

    def clear_diagnostics(self) -> None:
        """Drops every diagnostic at once."""
        self._handle.clear_diagnostics()

    def get_diagnostics(self) -> List[Dict[str, Any]]:
        """Every diagnostic currently anchored to the document, in no
        particular order: `[{"id", "start", "end", "severity", "message"}]`."""
        diagnostics: List[Dict[str, Any]] = self._handle.diagnostics()
        return diagnostics

    def set_annotation(self, line: int, text: str) -> int:
        """Sets `line`'s inline annotation (virtual text shown after its
        content -- git blame, a plugin's own commentary, …), replacing
        whatever annotation was on that line before. Returns the id a
        later `remove_annotation` takes it back out with."""
        annotation_id: int = self._handle.set_annotation(line, text)
        return annotation_id

    def remove_annotation(self, annotation_id: int) -> bool:
        """Removes the annotation `set_annotation` returned `annotation_id`
        for. Returns whether it was still there to remove."""
        return self._handle.remove_annotation(annotation_id)

    def clear_annotations(self) -> None:
        """Drops every annotation at once."""
        self._handle.clear_annotations()

    def get_annotations(self) -> List[Dict[str, Any]]:
        """Every annotation currently anchored to the document, in no
        particular order: `[{"id", "line", "text"}]`."""
        annotations: List[Dict[str, Any]] = self._handle.annotations()
        return annotations

    def get_bracket_match(self) -> Optional[Dict[str, Dict[str, int]]]:
        """`{"open": {"line", "col"}, "close": {"line", "col"}}` for the
        `()`/`[]`/`{}` pair the primary cursor sits on right now, or
        `None` if it isn't on one, or that one has no match in the
        buffer. Buffer positions, independent of which rows are
        currently scrolled into view."""
        bracket_match: Optional[Dict[str, Dict[str, int]]] = self._handle.bracket_match()
        return bracket_match

    def undo(self) -> bool:
        """Undoes one step of the document's history, independent of the
        active keymap -- for an Edit menu/toolbar item with no key to
        synthesize. Returns whether there was anything to undo."""
        return self._handle.undo()

    def redo(self) -> bool:
        """`undo`'s counterpart."""
        return self._handle.redo()

    def select_all(self) -> None:
        """Replaces every selection with one spanning the whole document
        -- the "Select All" an Edit menu wants, independent of either
        keymap's own grammar."""
        self._handle.select_all()

    def selected_text(self) -> Optional[str]:
        """The primary selection's plain text, or `None` for a bare
        cursor (nothing selected) -- for an Edit menu's Copy/Cut action to
        hand to the host's own clipboard integration (e.g. `pyperclip`);
        this binding has no system clipboard access of its own. Call
        before `cut()`, which deletes the selection."""
        return self._handle.selected_text()

    def copy(self) -> bool:
        """Marks the primary selection's text copied on the session's own
        in-process clipboard, so a later keymap-driven paste (vim's `p`,
        VS Code's `Ctrl-V`) sees it even when the host never calls
        `paste()` itself. `False` (a no-op) if the primary selection is a
        bare cursor."""
        return self._handle.copy()

    def cut(self) -> bool:
        """`copy`'s text, then deletes it as one undo step. `False` (a
        no-op) under the same condition as `copy()`."""
        return self._handle.cut()

    def paste(self, text: str) -> bool:
        """Inserts `text` at the primary cursor, replacing the primary
        selection first if there is one, as one undo step -- for an Edit
        menu's Paste action to feed in whatever the host's own system
        clipboard holds. Returns whether the document's text actually
        changed (`False` for an empty `text`)."""
        return self._handle.paste(text)

    def replace_range(self, start: int, end: int, text: str) -> bool:
        """Replaces the half-open character range `start..end` -- the
        same offset convention as `get_cursor_offset` -- with `text`, as
        one undo step, leaving the cursor just after it. For a completion
        popup's "accept" action: replace the typed prefix
        `word_at_cursor` found with the chosen item's full text, in place
        of synthesizing one Backspace key event per prefix character and
        a separate `paste`. `start`/`end` are clamped to the document's
        length and swapped if `start > end`, rather than raising. Returns
        whether the document's text actually changed."""
        return self._handle.replace_range(start, end, text)

    def word_at_cursor(self) -> Tuple[str, int]:
        """The identifier run (alphanumeric or `_`) immediately before
        the primary cursor, and the character offset --
        `get_cursor_offset`'s own convention, ready for
        `replace_range`'s own `start` -- where it begins. `("",
        get_cursor_offset())` when the cursor has no such character
        right before it."""
        result = self._handle.word_at_cursor()
        return (result["prefix"], result["start"])

    def handle_key(self, event: Any) -> bool:
        """Feeds one raw app event into the session, firing whichever of
        `on_change`/`on_selection_change`/`on_mode_changed`/`on_command`/
        `on_host_command` the most recent `CodeEditor(doc, ...)` render
        registered for exactly what changed. Returns whether the event
        was a `KeyPressed`/`CharTyped`, or a mouse press/drag/double-click/
        wheel scroll already resolved into an `Editor`-tagged event, that
        this session consumed -- forward it from the app's own `on_event`,
        gated on focus the same way for either kind of input, e.g.::

            app = App(80, 24,
                view=lambda: CodeEditor(doc, id="ed", keymap="vim", on_command=on_command),
                on_event=lambda e: app._focused_id == "ed" and doc.handle_key(e),
            )

        This session never checks an `Editor`-tagged event's own literal
        target id (it has no way to -- see `CodeEditorHandle`'s own Rust
        doc), so the `app._focused_id == "ed"` gate above is load-bearing
        for a host with more than one `CodeEditor` on screen, not just a
        convenience: it is what keeps a click on a *different* editor from
        also reaching this one. It still works for a click that starts
        here, since the native engine's click-to-focus sends `FocusChanged`
        ahead of the click's own event, so `_focused_id` already reads
        `"ed"` by the time that event's own `doc.handle_key` call runs.

        Only fetches the native handle's full document text (an
        O(document size) copy) when `on_change` is actually registered --
        a host with no `on_change` (or one that reads `doc.get_text()`
        itself instead) never pays that cost per key, even typing in a
        very large document.
        """
        result = self._handle.handle_event(event, include_text=self._on_change is not None)
        if not result.get("consumed", False):
            return False
        if result.get("text_changed") and self._on_change is not None:
            self._on_change(result.get("text", ""))
        if result.get("selection_changed") and self._on_selection_change is not None and result.get("selection"):
            self._on_selection_change(result["selection"])
        if result.get("mode_changed") and self._on_mode_changed is not None:
            self._on_mode_changed(result.get("mode", ""))
        if self._on_command is not None:
            for command in result.get("commands", []):
                self._on_command(command["name"], command["args"])
        if self._on_host_command is not None:
            for command in result.get("host_commands", []):
                self._on_host_command(command["name"], command["args"])
        return True


def CodeEditor(
    doc: Document,
    *,
    id: Optional[str] = None,
    keymap: Optional[Keymap] = None,
    language: Optional[str] = None,
    line_numbers: Optional[bool] = None,
    wrap: Optional[bool] = None,
    indent_width: Optional[int] = None,
    read_only: Optional[bool] = None,
    size: Optional[Tuple[int, int]] = None,
    on_change: Optional[Callable[[str], None]] = None,
    on_selection_change: Optional[Callable[[Dict[str, Any]], None]] = None,
    on_mode_changed: Optional[Callable[[str], None]] = None,
    on_command: Optional[Callable[[str, List[str]], None]] = None,
    on_host_command: Optional[Callable[[str, List[str]], None]] = None,
) -> Node:
    """Renders `doc`'s current state as an `Editor` leaf -- "any app, few
    lines" for a real, vim/VS-Code-engine-backed buffer. `id` should be
    given explicitly: `doc.handle_key`'s own recipe (`app._focused_id ==
    id`) needs a stable id to compare against. `keymap`, if given and
    different from `doc.get_keymap_name()`, swaps `doc`'s active keymap
    (`EditorWidget::set_keymap`) -- declarative, like every other
    MVU-rendered value here, rather than a construction-only choice.
    `language` (e.g. `"rust"`, `"sql"`), if given and different from
    `doc.get_language()`, attaches tree-sitter highlighting for it
    (`doc.set_language`) -- the same declarative, re-render-to-change
    shape as `keymap`, for a host that switches a buffer's language when
    it switches file. Raises `ValueError` for a language this build has
    no grammar compiled in for. `language=None` (the default) means
    "leave whatever `doc` already has alone", not "detach highlighting" --
    a declarative host can't detach through `CodeEditor` itself; call
    `doc.set_language(None)` imperatively instead. `line_numbers`, if
    given, shows (`True`) or hides (`False`) the line-number gutter
    (`doc.set_line_numbers`) -- declarative like `keymap`, so a host can
    drive it straight from a setting; `None` (the default) leaves
    whatever `doc` already has (shown, unless `Document(line_numbers=False)`
    or `doc.set_line_numbers(False)` hid it). `wrap`, if given, turns line
    wrap on (`True`) or off (`False`) when it differs from
    `doc.get_wrap()` (`doc.set_wrap`) -- declarative, like `line_numbers`;
    `None` (the default) leaves whatever `doc` already has (off, unless
    `doc.set_wrap(True)` turned it on). `indent_width`, if given and
    different from `doc.get_indent_width()`, sets the column width its
    per-line indent guides draw a rule at every multiple of
    (`doc.set_indent_width`) -- declarative, like `wrap`; `None` (the
    default) leaves whatever `doc` already has (no guides, unless
    `doc.set_indent_width(n)` turned them on). `read_only`, if given,
    turns read-only mode on (`True`) or off (`False`) when it differs from
    `doc.get_read_only()` (`doc.set_read_only`); `None` (the default)
    leaves whatever `doc` already has. `size`, if given, is the
    `(rows, cols)` real rendered viewport (`doc.set_viewport_size`) --
    forwarded on every render so wrap and scroll-into-view use the
    host's actual layout instead of the view's pre-layout default; `None`
    (the default) leaves relying on that default (and whatever size a
    previous direct `doc.set_viewport_size` call last reported).

    See this module's own doc for the beside-`Editor()` design decision,
    the one line of `on_event` wiring keyboard input still needs, and the
    pointer/scroll scope cut.
    """
    if keymap is not None and doc.get_keymap_name() != keymap:
        doc._handle.set_keymap(keymap)
    if language is not None and doc.get_language() != language:
        doc.set_language(language)
    if line_numbers is not None and doc.get_line_numbers() != line_numbers:
        doc.set_line_numbers(line_numbers)
    if wrap is not None and doc.get_wrap() != wrap:
        doc.set_wrap(wrap)
    if indent_width is not None and doc.get_indent_width() != indent_width:
        doc.set_indent_width(indent_width)
    if read_only is not None and doc.get_read_only() != read_only:
        doc.set_read_only(read_only)
    if size is not None:
        doc.set_viewport_size(size[0], size[1])
    doc._on_change = on_change
    doc._on_selection_change = on_selection_change
    doc._on_mode_changed = on_mode_changed
    doc._on_command = on_command
    doc._on_host_command = on_host_command

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        descriptor = doc._handle.descriptor_json()
        descriptor["id"] = node_id
        return {"id": node_id, "editor": descriptor}

    return Node("code_editor", id, {}, {}, build)
