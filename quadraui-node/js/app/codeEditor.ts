// `CodeEditor`/`Document` -- the L4 app-layer wrapper around
// `quadraui::app::EditorWidget` (the real vim/VS Code keymap engine, undo,
// and the built-in `:`/`/`/`?` command line), so a typed-in buffer with a
// real editing engine is "any app, few lines" the way `Button`/`TextField`
// already are. `Document` owns the native session
// (`../index.ts`'s `CodeEditorHandle`); `CodeEditor(doc, options)` renders
// its current state through the exact same `"editor"` wire leaf `./nodes.ts`'s
// `Editor()` builds by hand (see `CodeEditorHandle`'s own doc) and re-points
// `doc`'s callbacks at this frame's `options` every render, MVU-style.
//
// **This sits *beside* `Editor()`, not in place of it.** `Editor()` stays
// the low-level, display-only primitive (an app owns the buffer and
// re-renders the viewport by hand, as its own doc already prescribes for a
// read-mostly viewer -- a diff pane, a log tail). `CodeEditor` is the
// higher-level, host-owning widget for an app that just wants a real
// editing session with a few lines: it owns the `quadraui::app::EditorWidget`
// session server-side (vim/VS Code modes, undo, the command line) and
// exposes semantic events instead of raw keys.
//
// **Keyboard input still needs one line of app wiring.** `quadraui::Editor`
// (the native primitive both `Editor()` and `CodeEditor` render through)
// leaves every key unconsumed by design (see `Editor()`'s own doc) -- there
// is no per-node "while focused" key channel in this framework, only the
// app-level `onEvent` escape hatch every other "typed-in buffer" recipe
// here already uses. `Document.handleKey(event)` packages that recipe: an
// app forwards its own `onEvent` to it (gated on focus, the same
// `app._focusedId` check `Editor()`'s own test demonstrates) and gets every
// semantic event (`onChange`, `onSelectionChange`, `onModeChanged`,
// `onCommand`, `onHostCommand`) back through whichever `CodeEditor(doc,
// options)` call rendered the current frame.
//
// **Mouse press/drag/double-click and wheel scroll reach `handleKey` too**
// (the name predates them; it still covers every input this widget takes).
// The `"editor"` wire leaf `CodeEditor` renders is the exact shape a plain
// `Editor()` leaf would be, so this binding's own generic native-leaf
// pointer routing already resolves a press, drag, double-click or wheel
// gesture into an `Editor`-tagged event before `handleKey` ever sees it --
// the same `app._focusedId === id` gate already in place for keys covers
// these too, with no extra wiring: clicking a different widget moves focus
// there (`FocusChanged`, dispatched ahead of the click's own event) before
// the click itself arrives, so the gate already reads `false` for a click
// that lands elsewhere, and `true` for one that lands here. See
// `CodeEditorHandle`'s own Rust doc for the shared translation both legs
// go through.

import type { Node } from "./nodes";
import { CodeEditorHandle } from "../index";

/** A buffer position: zero-based line and character column. */
export interface DocPos {
  line: number;
  col: number;
}

/** The primary selection; a collapsed one (`anchor` equals `head`) is a bare cursor. */
export interface DocSelection {
  anchor: DocPos;
  head: DocPos;
}

/** One ex command/unrecognised keymap command the session reported -- see {@link CodeEditorOptions.onCommand}/{@link CodeEditorOptions.onHostCommand}. */
export interface DocCommand {
  name: string;
  args: string[];
}

/** A fold region: `start` is the always-visible header line, `end` the last hidden line (inclusive) -- see {@link Document.foldAt}. */
export interface DocFoldRegion {
  start: number;
  end: number;
}

/** LSP's own four diagnostic severities, worst first -- see {@link Document.setDiagnostic}. */
export type DiagnosticSeverity = "error" | "warning" | "information" | "hint";

/** One entry of {@link Document.getDiagnostics} -- a diagnostic anchored to a buffer span. */
export interface DocDiagnostic {
  id: number;
  start: DocPos;
  end: DocPos;
  severity: DiagnosticSeverity;
  message: string;
}

/** One entry of {@link Document.getAnnotations} -- a line's inline annotation (virtual text). */
export interface DocAnnotation {
  id: number;
  line: number;
  text: string;
}

/** {@link Document.getBracketMatch}'s result: the `()`/`[]`/`{}` pair the primary cursor sits on. */
export interface DocBracketMatch {
  open: DocPos;
  close: DocPos;
}

/** {@link Document.wordAtCursor}'s result: the identifier prefix right before the primary cursor, and its start offset. */
export interface DocWordAtCursor {
  prefix: string;
  start: number;
}

type HandleEventResult = {
  consumed: boolean;
  version?: number;
  edits?: unknown[];
  textChanged?: boolean;
  text?: string | null;
  selectionChanged?: boolean;
  selection?: DocSelection | null;
  modeChanged?: boolean;
  mode?: string;
  commands?: DocCommand[];
  hostCommands?: DocCommand[];
  message?: string | null;
};

/**
 * A `CodeEditor`'s editing session: owns the native
 * `quadraui::app::EditorWidget` (`CodeEditorHandle`), a real vim/VS Code
 * engine with undo and the built-in `:`/`/`/`?` command line. Construct one
 * outside the render loop (it is the host-owned state a `CodeEditor(doc,
 * options)` call renders, not something rebuilt every frame) and pass it
 * to every `CodeEditor` call that shows it.
 */
export class Document {
  /** @internal */
  readonly _handle: InstanceType<typeof CodeEditorHandle>;
  /** @internal -- re-pointed at the current frame's options by `CodeEditor`. */
  _onChange?: (text: string) => void;
  /** @internal */
  _onSelectionChange?: (selection: DocSelection) => void;
  /** @internal */
  _onModeChanged?: (mode: string) => void;
  /** @internal */
  _onCommand?: (name: string, args: string[]) => void;
  /** @internal */
  _onHostCommand?: (name: string, args: string[]) => void;

  /**
   * A fresh session on `text`, driven by `keymap` (defaults to `"vim"`),
   * with `undo` (defaults to `"linear"`) as the document's undo backend:
   * `"linear"` is `u`/`<C-r>` only (a fresh edit after an undo discards
   * whatever was undone); `"tree"` keeps every branch reachable,
   * including one a later edit abandons, at the cost of one extra
   * full-buffer snapshot per abandoned branch kept alive -- see
   * {@link Document.getUndoKind} and, once `undo` is `"tree"`,
   * `:earlier`/`:later`'s step-count form in the built-in `:` command
   * line. `language` (e.g. `"rust"`, `"sql"`), if given, attaches
   * tree-sitter highlighting for it up front -- see
   * {@link Document.setLanguage}. Throws for a language this build has
   * no grammar compiled in for. `lineNumbers` (default `true`) shows or
   * hides the line-number gutter -- see {@link Document.setLineNumbers}.
   */
  constructor(
    text: string,
    keymap: "vim" | "vscode" = "vim",
    language?: string,
    undo: "linear" | "tree" = "linear",
    lineNumbers = true,
  ) {
    this._handle = new CodeEditorHandle(text, keymap, language ?? null, undo, lineNumbers);
  }

  /**
   * A second `Document` on this one's own buffer -- e.g. a split pane or
   * a read-only preview beside the main editor. It has its own cursor,
   * selections, folds, mode, read-only flag, diagnostics, annotations
   * and `CodeEditor(...)` callbacks, but edits land in the same text and
   * the same undo history: whatever either one types is visible through
   * the other immediately. It starts with a fresh keymap of the same
   * name as this one's, this one's line-number setting, and writable.
   */
  share(): Document {
    const shared = Object.create(Document.prototype) as Document;
    (shared as { _handle: InstanceType<typeof CodeEditorHandle> })._handle = this._handle.shareDocument();
    return shared;
  }

  /**
   * Whether `other` edits the same buffer as this `Document` -- `true`
   * for every {@link Document.share} made from it (or from one of
   * those), `false` for an independently constructed one even with the
   * same text.
   */
  sharesDocumentWith(other: Document): boolean {
    return this._handle.sharesDocumentWith(other._handle);
  }

  /** Whether this `Document` refuses edits -- see {@link Document.setReadOnly}. */
  getReadOnly(): boolean {
    return this._handle.readOnly();
  }

  /**
   * Turns read-only mode on or off. While on, typed keys, the `:` command
   * line, `cut`, `paste`, `undo` and `redo` leave the text unchanged (the
   * session message says why, and `onChange` doesn't fire); navigation,
   * selection, search and `copy` keep working, and `setText` still
   * replaces the text -- loading new content into a viewer is not the
   * user editing it. Per `Document`: a {@link Document.share} sibling
   * keeps its own setting. See `CodeEditor`'s own `readOnly` option for
   * the declarative form.
   */
  setReadOnly(readOnly: boolean): void {
    this._handle.setReadOnly(readOnly);
  }

  /** The document's whole text. */
  getText(): string {
    return this._handle.text();
  }

  /** Replaces the whole document's text in one undo step. */
  setText(text: string): void {
    this._handle.setText(text);
  }

  /** The primary selection (a collapsed one is just a cursor). */
  getSelection(): DocSelection {
    return this._handle.selection() as DocSelection;
  }

  /** The primary cursor's character offset from the start of the document. */
  getCursorOffset(): number {
    return this._handle.cursorOffset();
  }

  /** The keymap's current mode label (`"Normal"`, `"Insert"`, `"Command"` while the built-in `:` line is open, …). */
  getModeLabel(): string {
    return this._handle.modeLabel();
  }

  /** The active keymap's name: `"vim"` or `"vscode"`. */
  getKeymapName(): string {
    return this._handle.keymapName();
  }

  /**
   * Which prompt is open right now, if any: `"command"` for the
   * built-in `:` line, `"search_forward"`/`"search_backward"` for
   * `/`/`?` -- or `null` when none is open. {@link Document.openSearch}/
   * {@link Document.cancelPrompt} themselves track this transient state
   * under either keymap, since `EditorWidget` never gates them on one --
   * but only the vim keymap's own grammar actually runs a submitted
   * search or command line (see {@link Document.openSearch}'s own doc).
   */
  getPromptKind(): "command" | "search_forward" | "search_backward" | null {
    return (this._handle.promptKind() as "command" | "search_forward" | "search_backward" | null) ?? null;
  }

  /**
   * The text typed into the open prompt so far, without its leading
   * `:`/`/`/`?` glyph -- `null` when no prompt is open.
   */
  getPromptInput(): string | null {
    return this._handle.promptInput() ?? null;
  }

  /**
   * The open prompt's own cursor, as a byte offset into
   * {@link Document.getPromptInput}'s result -- `null` when no prompt
   * is open.
   */
  getPromptCursor(): number | null {
    return this._handle.promptCursor() ?? null;
  }

  /**
   * Opens the built-in search prompt with no key to synthesize --
   * `forward` true for `/`, false for `?` -- for a host's own Find/Find
   * Previous menu item or toolbar button, instead of synthesizing the
   * trigger key. A later {@link Document.handleKey} call feeding the
   * typed pattern and an Enter key submits it exactly as a raw `/`/`?`
   * keystroke would: only the active vim keymap's own search grammar
   * runs the match jump (`vscode`'s has none, so the prompt still opens
   * and tracks typed text, but Enter is a no-op).
   */
  openSearch(forward: boolean): void {
    this._handle.openSearch(forward);
  }

  /**
   * Closes whichever prompt is open without acting on it, the same as
   * the user pressing Escape while typing one -- for a host's own
   * Cancel affordance with no key to synthesize.
   */
  cancelPrompt(): void {
    this._handle.cancelPrompt();
  }

  /**
   * Which undo backend this session's document uses -- `"linear"` or
   * `"tree"`, set once at construction via `undo` (see the constructor's
   * own doc).
   */
  getUndoKind(): "linear" | "tree" {
    return (this._handle.undoKind() as "linear" | "tree" | null) ?? "linear";
  }

  /** The LSP-style id (`"rust"`, `"sql"`, …) of the language currently highlighted, or `null` if none is attached. */
  getLanguage(): string | null {
    return this._handle.language();
  }

  /**
   * Attaches tree-sitter highlighting for `language` (an LSP-style id like
   * `"rust"`, or a markdown fence name like `"py"`/`"js"`) -- for a host
   * switching to a different file. `null`/`undefined` detaches
   * highlighting entirely. Throws for a language this build has no
   * grammar compiled in for.
   */
  setLanguage(language: string | null | undefined): void {
    this._handle.setLanguage(language ?? null);
  }

  /** Whether the line-number gutter is shown. */
  getLineNumbers(): boolean {
    return this._handle.lineNumbers();
  }

  /** Shows or hides the line-number gutter; the next render reflects it. */
  setLineNumbers(lineNumbers: boolean): void {
    this._handle.setLineNumbers(lineNumbers);
  }

  /**
   * Informs the session of the real rendered viewport size, in cells --
   * see `CodeEditorHandle.setViewportSize`. Optional: scroll-to-cursor
   * behaves reasonably without it (a 200-line floor keeps
   * `descriptorJson` painting a full first frame), this just sharpens it
   * once the host knows its own layout.
   */
  setViewportSize(rows: number, cols: number): void {
    this._handle.setViewportSize(rows, cols);
  }

  /** Whether the view wraps long lines at the viewport edge instead of scrolling horizontally. */
  getWrap(): boolean {
    return this._handle.wrap();
  }

  /** Turns line wrap on or off; the next render reflects it. */
  setWrap(wrap: boolean): void {
    this._handle.setWrap(wrap);
  }

  /**
   * Records `start..=end` as a fold region without opening or closing
   * it -- a later {@link Document.closeFold}/{@link Document.toggleFold}
   * call with the same bounds recloses exactly this region.
   */
  defineFold(start: number, end: number): void {
    this._handle.defineFold(start, end);
  }

  /** Closes the fold spanning `start..=end`, hiding lines `start+1..=end` under the always-visible header line `start`. */
  closeFold(start: number, end: number): void {
    this._handle.closeFold(start, end);
  }

  /**
   * Opens (reveals) the fold whose header is `start`, keeping its
   * definition for a later {@link Document.closeFold}/{@link Document.toggleFold}
   * to reclose the exact same span.
   */
  openFold(start: number): void {
    this._handle.openFold(start);
  }

  /** Opens every fold in the view, keeping every definition. */
  openAllFolds(): void {
    this._handle.openAllFolds();
  }

  /** `{start, end}` for the closed fold whose header is `line`, or `null` if `line` isn't a fold header right now. */
  foldAt(line: number): DocFoldRegion | null {
    return this._handle.foldAt(line) as DocFoldRegion | null;
  }

  /**
   * Toggles the fold at `line`, like vim's `za`: opens the closed fold
   * around `line` if there is one; otherwise closes the innermost fold
   * already defined there, or -- when nothing is defined yet -- an
   * indent-derived range detected around `line`. Returns whether the
   * view's fold state changed.
   */
  toggleFold(line: number): boolean {
    return this._handle.toggleFold(line);
  }

  /** The column width the per-line indent guides in a render read off `descriptorJson` draw a rule at every multiple of -- `0` (the default) draws none. */
  getIndentWidth(): number {
    return this._handle.indentWidth();
  }

  /** Sets {@link Document.getIndentWidth}; the next render reflects it. */
  setIndentWidth(indentWidth: number): void {
    this._handle.setIndentWidth(indentWidth);
  }

  /**
   * Adds a diagnostic over the buffer span `startLine:startCol` ..
   * `endLine:endCol` -- painted as that span's squiggle and the
   * worst-severity glyph in the line-number gutter on the next render,
   * and shifted (or dropped once its own text is deleted) with every
   * later edit. Throws for a `severity` other than LSP's own four.
   * Returns the id a later {@link Document.removeDiagnostic} takes it
   * back out with.
   */
  setDiagnostic(
    startLine: number,
    startCol: number,
    endLine: number,
    endCol: number,
    severity: DiagnosticSeverity,
    message: string,
  ): number {
    return this._handle.setDiagnostic(startLine, startCol, endLine, endCol, severity, message);
  }

  /** Removes the diagnostic {@link Document.setDiagnostic} returned `id` for. Returns whether it was still there to remove. */
  removeDiagnostic(id: number): boolean {
    return this._handle.removeDiagnostic(id);
  }

  /** Drops every diagnostic at once. */
  clearDiagnostics(): void {
    this._handle.clearDiagnostics();
  }

  /** Every diagnostic currently anchored to the document, in no particular order. */
  getDiagnostics(): DocDiagnostic[] {
    return this._handle.diagnostics() as DocDiagnostic[];
  }

  /**
   * Sets `line`'s inline annotation (virtual text shown after its
   * content -- git blame, a plugin's own commentary, …), replacing
   * whatever annotation was on that line before. Returns the id a later
   * {@link Document.removeAnnotation} takes it back out with.
   */
  setAnnotation(line: number, text: string): number {
    return this._handle.setAnnotation(line, text);
  }

  /** Removes the annotation {@link Document.setAnnotation} returned `id` for. Returns whether it was still there to remove. */
  removeAnnotation(id: number): boolean {
    return this._handle.removeAnnotation(id);
  }

  /** Drops every annotation at once. */
  clearAnnotations(): void {
    this._handle.clearAnnotations();
  }

  /** Every annotation currently anchored to the document, in no particular order. */
  getAnnotations(): DocAnnotation[] {
    return this._handle.annotations() as DocAnnotation[];
  }

  /**
   * The `()`/`[]`/`{}` pair the primary cursor sits on right now, or
   * `null` if it isn't on one, or that one has no match in the buffer.
   * Buffer positions, independent of which rows are currently scrolled
   * into view.
   */
  getBracketMatch(): DocBracketMatch | null {
    return this._handle.bracketMatch() as DocBracketMatch | null;
  }

  /**
   * Undoes one step of the document's history, independent of the
   * active keymap -- for an Edit menu/toolbar item with no key to
   * synthesize. Returns whether there was anything to undo.
   */
  undo(): boolean {
    return this._handle.undo();
  }

  /** {@link Document.undo}'s counterpart. */
  redo(): boolean {
    return this._handle.redo();
  }

  /**
   * Replaces every selection with one spanning the whole document -- the
   * "Select All" an Edit menu wants, independent of either keymap's own
   * grammar.
   */
  selectAll(): void {
    this._handle.selectAll();
  }

  /**
   * The primary selection's plain text, or `null` for a bare cursor
   * (nothing selected) -- for an Edit menu's Copy/Cut action to hand to
   * the host's own clipboard integration (e.g. Electron's `clipboard`);
   * this binding has no system clipboard access of its own. Call before
   * {@link Document.cut}, which deletes the selection.
   */
  selectedText(): string | null {
    return this._handle.selectedText();
  }

  /**
   * Marks the primary selection's text copied on the session's own
   * in-process clipboard, so a later keymap-driven paste (vim's `p`, VS
   * Code's `Ctrl-V`) sees it even when the host never calls
   * {@link Document.paste} itself. `false` (a no-op) if the primary
   * selection is a bare cursor.
   */
  copy(): boolean {
    return this._handle.copy();
  }

  /**
   * {@link Document.copy}'s text, then deletes it as one undo step.
   * `false` (a no-op) under the same condition as `copy()`.
   */
  cut(): boolean {
    return this._handle.cut();
  }

  /**
   * Inserts `text` at the primary cursor, replacing the primary selection
   * first if there is one, as one undo step -- for an Edit menu's Paste
   * action to feed in whatever the host's own system clipboard holds.
   * Returns whether the document's text actually changed (`false` for an
   * empty `text`).
   */
  paste(text: string): boolean {
    return this._handle.paste(text);
  }

  /**
   * Replaces the half-open character range `start..end` -- the same
   * offset convention as {@link Document.getCursorOffset} -- with
   * `text`, as one undo step, leaving the cursor just after it. For a
   * completion popup's "accept" action: replace the typed prefix
   * {@link Document.wordAtCursor} found with the chosen item's full
   * text, in place of synthesizing one Backspace key event per prefix
   * character and a separate {@link Document.paste}. `start`/`end` are
   * clamped to the document's length and swapped if `start > end`,
   * rather than throwing. Returns whether the document's text actually
   * changed.
   */
  replaceRange(start: number, end: number, text: string): boolean {
    return this._handle.replaceRange(start, end, text);
  }

  /**
   * The identifier run (alphanumeric or `_`) immediately before the
   * primary cursor, and the character offset -- {@link Document.getCursorOffset}'s
   * own convention, ready for {@link Document.replaceRange}'s own
   * `start` -- where it begins. `{prefix: "", start: }` the cursor's own
   * offset when the cursor has no such character right before it.
   */
  wordAtCursor(): DocWordAtCursor {
    return this._handle.wordAtCursor() as DocWordAtCursor;
  }

  /**
   * Feeds one raw app event into the session, firing whichever of
   * `onChange`/`onSelectionChange`/`onModeChanged`/`onCommand`/
   * `onHostCommand` the most recent `CodeEditor(doc, options)` render
   * registered for exactly what changed. Returns whether the event was a
   * `KeyPressed`/`CharTyped`, or a mouse press/drag/double-click/wheel
   * scroll already resolved into an `Editor`-tagged event, that this
   * session consumed -- forward it from the app's own `onEvent`, gated
   * on focus the same way for either kind of input, e.g.:
   *
   * ```ts
   * const app = new App(80, 24, {
   *   view: () => CodeEditor(doc, { id: "ed", keymap: "vim", onCommand }),
   *   onEvent: (e) => app._focusedId === "ed" && doc.handleKey(e),
   * });
   * ```
   *
   * This session never checks an `Editor`-tagged event's own literal
   * target id (it has no way to -- see `CodeEditorHandle`'s own Rust
   * doc), so the `app._focusedId === "ed"` gate above is load-bearing
   * for a host with more than one `CodeEditor` on screen, not just a
   * convenience: it is what keeps a click on a *different* editor from
   * also reaching this one. It still works for a click that starts
   * here, since the native engine's click-to-focus sends `FocusChanged`
   * ahead of the click's own event, so `_focusedId` already reads
   * `"ed"` by the time that event's own `doc.handleKey` call runs.
   *
   * Only fetches the native handle's full document text (an
   * O(document size) copy across the N-API boundary) when `onChange` is
   * actually registered -- a host with no `onChange` (or one that reads
   * `doc.getText()` itself instead) never pays that cost per key, even
   * typing in a very large document.
   */
  handleKey(event: unknown): boolean {
    const result = this._handle.handleEvent(event, this._onChange !== undefined) as HandleEventResult;
    if (!result.consumed) {
      return false;
    }
    if (result.textChanged && this._onChange !== undefined) {
      this._onChange(result.text ?? "");
    }
    if (result.selectionChanged && this._onSelectionChange !== undefined && result.selection) {
      this._onSelectionChange(result.selection);
    }
    if (result.modeChanged && this._onModeChanged !== undefined) {
      this._onModeChanged(result.mode ?? "");
    }
    if (this._onCommand !== undefined) {
      for (const { name, args } of result.commands ?? []) {
        this._onCommand(name, args);
      }
    }
    if (this._onHostCommand !== undefined) {
      for (const { name, args } of result.hostCommands ?? []) {
        this._onHostCommand(name, args);
      }
    }
    return true;
  }
}

export interface CodeEditorOptions {
  /** This editor's own wire id -- give one explicitly, since `doc.handleKey`'s own recipe (`app._focusedId === id`) needs a stable id to compare against. */
  id?: string;
  /**
   * Swaps `doc`'s active keymap to match, via `EditorWidget::set_keymap`,
   * when it differs from `doc.getKeymapName()` -- declarative, like every
   * other MVU-rendered value here, rather than a construction-only choice.
   * Leave unset to drive the keymap from `doc`'s own construction instead.
   */
  keymap?: "vim" | "vscode";
  /**
   * A syntax-highlighting hint (e.g. `"rust"`, `"sql"`), if given and
   * different from `doc.getLanguage()`, attaches tree-sitter highlighting
   * for it (`doc.setLanguage`) -- declarative, like every other
   * MVU-rendered value here, for a host that switches a buffer's
   * language when it switches file. Throws for a language this build has
   * no grammar compiled in for. Leaving this unset (the default) means
   * "leave whatever `doc` already has alone", not "detach highlighting" --
   * a declarative caller can't detach through `CodeEditor` itself; call
   * `doc.setLanguage(null)` imperatively instead.
   */
  language?: string;
  /**
   * Shows (`true`) or hides (`false`) the line-number gutter
   * (`doc.setLineNumbers`) when given and different from
   * `doc.getLineNumbers()` -- declarative, like `keymap`, so a host can
   * drive it straight from a setting. Leave unset (the default) to keep
   * whatever `doc` already has (shown, unless `new Document(..., false)`
   * or `doc.setLineNumbers(false)` hid it).
   */
  lineNumbers?: boolean;
  /**
   * Turns line wrap on (`true`) or off (`false`) via `doc.setWrap` when
   * given and different from `doc.getWrap()` -- declarative, like
   * `lineNumbers`. Leave unset (the default) to keep whatever `doc`
   * already has (off, unless `new Document(...)` followed by
   * `doc.setWrap(true)` turned it on).
   */
  wrap?: boolean;
  /**
   * Sets the column width `doc`'s per-line indent guides draw a rule at
   * every multiple of (`doc.setIndentWidth`) when given and different
   * from `doc.getIndentWidth()` -- declarative, like `wrap`. Leave unset
   * (the default) to keep whatever `doc` already has (no guides, unless
   * `doc.setIndentWidth(n)` turned them on).
   */
  indentWidth?: number;
  /**
   * Turns read-only mode on (`true`) or off (`false`) via
   * `doc.setReadOnly` when given and different from `doc.getReadOnly()`
   * -- declarative, like `wrap`. Leave unset (the default) to keep
   * whatever `doc` already has.
   */
  readOnly?: boolean;
  /**
   * The real rendered viewport size, in rows/cols -- forwarded to
   * `doc.setViewportSize` on every render so wrap and scroll-into-view
   * use the host's actual layout instead of the view's pre-layout
   * default. Leave unset to keep relying on that default (and whatever
   * size a previous direct `doc.setViewportSize` call last reported).
   */
  size?: [rows: number, cols: number];
  /** Fires with the session's new text whenever a key this editor consumed changed it (typing, undo/redo, `:s`, …). */
  onChange?: (text: string) => void;
  /** Fires with the session's new selection whenever a consumed key moved the cursor or changed the selection. */
  onSelectionChange?: (selection: DocSelection) => void;
  /** Fires with the keymap's new mode label whenever a consumed key changed it (Insert/Normal, Alt-M-style mode switches, the `:`/`/` prompt opening or closing). */
  onModeChanged?: (mode: string) => void;
  /** Fires once per ex command a submitted `:` command line left unhandled (e.g. `:w`, `:q`) -- the "command" event. */
  onCommand?: (name: string, args: string[]) => void;
  /** Fires once per command the active keymap routed straight to the host, bypassing the `:` command line entirely -- the "host_command" event. */
  onHostCommand?: (name: string, args: string[]) => void;
}

/**
 * Renders `doc`'s current state as an `Editor` leaf -- "any app, few lines"
 * for a real, vim/VS-Code-engine-backed buffer. See this module's own doc
 * for the beside-`Editor()` design decision and the one line of `onEvent`
 * wiring keyboard and mouse input both share.
 */
export function CodeEditor(doc: Document, options: CodeEditorOptions = {}): Node {
  const {
    id = null,
    keymap,
    language,
    lineNumbers,
    wrap,
    indentWidth,
    readOnly,
    size,
    onChange,
    onSelectionChange,
    onModeChanged,
    onCommand,
    onHostCommand,
  } = options;

  if (keymap !== undefined && doc.getKeymapName() !== keymap) {
    doc._handle.setKeymap(keymap);
  }
  if (language !== undefined && doc.getLanguage() !== language) {
    doc.setLanguage(language);
  }
  if (lineNumbers !== undefined && doc.getLineNumbers() !== lineNumbers) {
    doc.setLineNumbers(lineNumbers);
  }
  if (wrap !== undefined && doc.getWrap() !== wrap) {
    doc.setWrap(wrap);
  }
  if (indentWidth !== undefined && doc.getIndentWidth() !== indentWidth) {
    doc.setIndentWidth(indentWidth);
  }
  if (readOnly !== undefined && doc.getReadOnly() !== readOnly) {
    doc.setReadOnly(readOnly);
  }
  if (size !== undefined) {
    doc.setViewportSize(size[0], size[1]);
  }
  doc._onChange = onChange;
  doc._onSelectionChange = onSelectionChange;
  doc._onModeChanged = onModeChanged;
  doc._onCommand = onCommand;
  doc._onHostCommand = onHostCommand;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const descriptor = doc._handle.descriptorJson() as Record<string, unknown>;
    descriptor.id = nodeId;
    return { id: nodeId, editor: descriptor };
  }

  return { kind: "code_editor", id, callbacks: {}, children: {}, build };
}
