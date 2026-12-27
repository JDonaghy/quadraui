// Black-box coverage for the app layer's `CodeEditor`/`Document`, driven
// through `@quadraui/node/testing`'s harness: a real `EditorWidget` session
// (vim keys, undo, the built-in `:` command line) behind the same "editor"
// wire leaf `Editor()` already renders.

const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, CodeEditor, Column, Document, Menu, MenuBar, MenuItem, MenuSeparator } = require("@quadraui/node/app");
const { harness } = require("@quadraui/node/testing");

function editorApp(doc: InstanceType<typeof Document>, handlers: Record<string, unknown> = {}, language?: string) {
  // `_renderCtx` captures the most recent frame's `RenderCtx` so a
  // theme-colour test can look up a token (`themeToken`) without a
  // separate render pass -- `QuiApp` has no standalone `theme()` getter on
  // this binding the way `quadraui-py`'s own `QuiApp.theme()` does.
  const captured: { ctx?: { themeToken(name: string): { r: number; g: number; b: number } | null } } = {};
  const app: any = new App(40, 10, {
    view: (ctx: { themeToken(name: string): { r: number; g: number; b: number } | null }) => {
      captured.ctx = ctx;
      return Column([CodeEditor(doc, { id: "ed", keymap: "vim", language, ...handlers })]);
    },
    onEvent: (e: unknown) => app._focusedId === "ed" && doc.handleKey(e),
  });
  app._renderCtx = captured;
  return app;
}

/** `[fg_r, fg_g, fg_b]` for theme colour role `name`, via the most recent frame's `RenderCtx.themeToken`. */
function themeColor(app: any, name: string): number[] {
  const token = app._renderCtx.ctx.themeToken(name);
  return [token.r, token.g, token.b];
}

test("CodeEditor renders the document's text through the editor leaf", () => {
  const doc = new Document("hello\nworld", "vim");
  const app = editorApp(doc);
  const h = harness(app);
  const editor = h.find({ role: "editor" });
  assert.equal(editor.id, "ed");
  h.assertText("hello", "world");
});

test("CodeEditor typing in Insert mode edits the document and fires onChange", () => {
  const doc = new Document("hi", "vim");
  const changes: string[] = [];
  const app = editorApp(doc, { onChange: (text: string) => changes.push(text) });
  const h = harness(app);
  h.focus("ed");
  h.press("i");
  h.type("!!");
  assert.deepEqual(changes, ["!hi", "!!hi"]);
  assert.equal(doc.getText(), "!!hi");
  h.assertText("!!hi");
});

test("CodeEditor undo reverts the last change and fires onChange again", () => {
  const doc = new Document("hi", "vim");
  const changes: string[] = [];
  const app = editorApp(doc, { onChange: (text: string) => changes.push(text) });
  const h = harness(app);
  h.focus("ed");
  h.press("i");
  h.type("x");
  assert.equal(doc.getText(), "xhi");
  h.press("Escape");
  h.press("u");
  assert.equal(doc.getText(), "hi");
  assert.deepEqual(changes, ["xhi", "hi"]);
});

test("CodeEditor Alt-M (the example app's own binding) switches the active keymap", () => {
  const doc = new Document("hi", "vim");
  const state = { keymap: "vim" as "vim" | "vscode" };
  const modeChanges: string[] = [];
  const app = new App(40, 10, {
    view: () =>
      Column([
        CodeEditor(doc, {
          id: "ed",
          keymap: state.keymap,
          onModeChanged: (mode: string) => modeChanges.push(mode),
        }),
      ]),
    onEvent: (e: unknown) => {
      if (
        typeof e === "object" &&
        e !== null &&
        "KeyPressed" in (e as Record<string, unknown>) &&
        (e as any).KeyPressed.key?.Char?.toLowerCase() === "m" &&
        (e as any).KeyPressed.modifiers?.alt
      ) {
        state.keymap = state.keymap === "vim" ? "vscode" : "vim";
        return true;
      }
      return app._focusedId === "ed" && doc.handleKey(e);
    },
  });
  const h = harness(app);
  h.focus("ed");
  assert.equal(doc.getKeymapName(), "vim");
  h.press("m", { alt: true });
  assert.equal(doc.getKeymapName(), "vscode", "Alt-M switched the active keymap");
  h.press("m", { alt: true });
  assert.equal(doc.getKeymapName(), "vim", "Alt-M switches back");
});

test("CodeEditor ':s' via the built-in command line substitutes text and fires onChange", () => {
  const doc = new Document("foo bar", "vim");
  const changes: string[] = [];
  const app = editorApp(doc, { onChange: (text: string) => changes.push(text) });
  const h = harness(app);
  h.focus("ed");
  h.press(":");
  h.type("s/foo/baz/");
  h.press("Enter");
  assert.equal(doc.getText(), "baz bar");
  assert.ok(changes.includes("baz bar"));
  h.assertText("baz bar");
  h.assertNotText("foo bar");
});

test("CodeEditor ':w' via the command line arrives as a command event", () => {
  const doc = new Document("hi", "vim");
  const commands: Array<[string, string[]]> = [];
  const app = editorApp(doc, { onCommand: (name: string, args: string[]) => commands.push([name, args]) });
  const h = harness(app);
  h.focus("ed");
  h.press(":");
  h.type("w");
  h.press("Enter");
  assert.deepEqual(commands, [["w", []]]);
  // ":w" is not a buffer edit -- the document itself is unchanged.
  assert.equal(doc.getText(), "hi");
});

function colon(h: any, line: string) {
  h.press(":");
  h.type(line);
  h.press("Enter");
}

test("CodeEditor undo tree keeps an abandoned branch reachable via earlier/later", () => {
  const doc = new Document("", "vim", undefined, "tree");
  assert.equal(doc.getUndoKind(), "tree");
  const app = editorApp(doc);
  const h = harness(app);
  h.focus("ed");

  h.press("i");
  h.type("a");
  h.press("Escape");
  assert.equal(doc.getText(), "a");
  h.assertText("a");

  // Back to the shared root, then a fresh edit abandons the "a" branch --
  // a plain linear undo history would have discarded it for good.
  colon(h, "earlier 1");
  assert.equal(doc.getText(), "");
  h.press("i");
  h.type("b");
  h.press("Escape");
  assert.equal(doc.getText(), "b");
  h.assertText("b");

  // ":earlier 1" from "b" crosses into "a" -- the branch a plain `u`
  // from "b" (whose tree parent is the shared root) cannot reach.
  colon(h, "earlier 1");
  assert.equal(doc.getText(), "a");
  h.assertText("a");

  // ":later 1" steps forward again, landing back on "b".
  colon(h, "later 1");
  assert.equal(doc.getText(), "b");
  h.assertText("b");
});

test("CodeEditor default undo kind is linear", () => {
  const doc = new Document("hi", "vim");
  assert.equal(doc.getUndoKind(), "linear");
});

test("Document undo/redo/cut/copy/paste/selectAll work with no keys to synthesize", () => {
  const doc = new Document("hello world", "vim");

  doc.selectAll();
  assert.deepEqual(doc.getSelection(), { anchor: { line: 0, col: 0 }, head: { line: 0, col: 11 } });
  assert.equal(doc.selectedText(), "hello world");

  // A host's Copy action: read the text for its own clipboard, then mark
  // it copied on the session so a later keymap `p`/Ctrl-V still sees it.
  assert.equal(doc.copy(), true);

  // A host's Cut action: the same read, then delete as one undo step.
  assert.equal(doc.cut(), true);
  assert.equal(doc.getText(), "");
  assert.equal(doc.selectedText(), null, "a bare cursor has nothing selected");

  assert.equal(doc.undo(), true);
  assert.equal(doc.getText(), "hello world");

  assert.equal(doc.redo(), true);
  assert.equal(doc.getText(), "");

  assert.equal(doc.paste("goodbye"), true);
  assert.equal(doc.getText(), "goodbye");

  // An empty paste is a reported no-op, not a zero-width edit.
  assert.equal(doc.paste(""), false);
  assert.equal(doc.getText(), "goodbye");

  // Undoing past the oldest change is also a reported no-op.
  for (let i = 0; i < 10; i++) {
    doc.undo();
  }
  assert.equal(doc.undo(), false);
});

// The literal gap `examples/db_client_app.ts`'s own `&Edit` menu names
// (its disabled menu's own comment): an `onActivate` handler for a real
// `MenuBar` click can now call straight through to
// `Document.selectAll`/`cut`/`undo`, with no key synthesis in between. A
// fresh `App`/harness per click, like every other `MenuBar` driver test
// here -- reopening the same dropdown a second time in one harness is
// `MenuBar`'s own click-routing quirk, unrelated to this binding.
function editMenuApp(doc: InstanceType<typeof Document>, itemId: string, onActivate: () => void): any {
  const app: any = new App(60, 20, {
    view: () =>
      Column([
        MenuBar([Menu("&Edit", [MenuItem("Do It", { id: itemId })], { id: "menu:edit" })], {
          id: "menubar:main",
          onActivate: (activatedId: string) => activatedId === itemId && onActivate(),
        }),
        CodeEditor(doc, { id: "ed", keymap: "vim" }),
      ]),
    onEvent: (e: unknown) => app._focusedId === "ed" && doc.handleKey(e),
  });
  return app;
}

function clickTheOnlyEditItem(h: any): void {
  h.focus("menubar:main");
  h.press("F10");
  h.press("Enter");
  h.clickText("Do It");
}

test("Edit menu click Select All drives the document with no keys to synthesize", () => {
  const doc = new Document("hello", "vim");
  const h = harness(editMenuApp(doc, "menu:edit:select-all", () => doc.selectAll()));
  clickTheOnlyEditItem(h);
  assert.deepEqual(doc.getSelection(), { anchor: { line: 0, col: 0 }, head: { line: 0, col: 5 } });
});

test("Edit menu click Cut drives the document with no keys to synthesize", () => {
  const doc = new Document("hello", "vim");
  doc.selectAll();
  const h = harness(editMenuApp(doc, "menu:edit:cut", () => doc.cut()));
  clickTheOnlyEditItem(h);
  assert.equal(doc.getText(), "");
});

test("Edit menu click Undo drives the document with no keys to synthesize", () => {
  const doc = new Document("hello", "vim");
  doc.selectAll();
  doc.cut();
  assert.equal(doc.getText(), "");
  const h = harness(editMenuApp(doc, "menu:edit:undo", () => doc.undo()));
  clickTheOnlyEditItem(h);
  assert.equal(doc.getText(), "hello");
});

function locateText(app: any, needle: string): [number, number] {
  const lines = app.screen().split("\n");
  for (let y = 0; y < lines.length; y++) {
    const x = lines[y].indexOf(needle);
    if (x !== -1) {
      return [x, y];
    }
  }
  throw new Error(`${JSON.stringify(needle)} not on screen:\n${app.screen()}`);
}

test("CodeEditor language colours Rust keywords and strings through the theme", () => {
  const doc = new Document('fn main() {\n    let greeting = "hello";\n}', "vim", "rust");
  assert.equal(doc.getLanguage(), "rust");
  const app = editorApp(doc);
  const h = harness(app);
  h.assertText("fn main");
  h.assertText('"hello"');

  const keywordFg = themeColor(app, "accent_fg");
  const stringFg = themeColor(app, "match_fg");

  // `+1`: the document's own default cursor sits on `fn`'s first column
  // before anything focuses the editor, and a cursor cell paints
  // inverted, not its span's own colour.
  const [fx, fy] = locateText(h.qui, "fn");
  assert.deepEqual(h.qui.cellColors(fx + 1, fy)[0], keywordFg);

  const [hx, hy] = locateText(h.qui, "hello");
  assert.deepEqual(h.qui.cellColors(hx, hy)[0], stringFg);

  // `greeting` (the `let` binding's own name) isn't any capture the Rust
  // query names -- plain text, neither colour.
  const [gx, gy] = locateText(h.qui, "greeting");
  const plainFg = h.qui.cellColors(gx, gy)[0];
  assert.notDeepEqual(plainFg, keywordFg);
  assert.notDeepEqual(plainFg, stringFg);
});

test("CodeEditor language option on render attaches highlighting declaratively", () => {
  const doc = new Document("SELECT 1", "vim");
  assert.equal(doc.getLanguage(), null);
  const app = editorApp(doc, {}, "sql");
  assert.equal(doc.getLanguage(), "sql");
  const h = harness(app);

  const keywordFg = themeColor(app, "accent_fg");
  const [sx, sy] = locateText(h.qui, "SELECT");
  assert.deepEqual(h.qui.cellColors(sx + 1, sy)[0], keywordFg);
});

test("CodeEditor unknown language throws instead of silently skipping highlighting", () => {
  assert.throws(() => new Document("x", "vim", "not-a-real-language"));
});

test("CodeEditor language alias across renders keeps highlighting attached", () => {
  // A render passing a different alias for the same canonical language
  // ("py" then "python", both SyntaxLanguage::Python) must not throw,
  // must not drop highlighting, and must leave getLanguage() at the
  // canonical id either way -- CodeEditor's own `doc.getLanguage() !==
  // language` guard always fires for this pair ("python" !== "py"), so
  // this is only safe because CodeEditorHandle.setLanguage resolves both
  // names and treats the second call as a no-op underneath it.
  const doc = new Document("print(1)", "vim", "py");
  assert.equal(doc.getLanguage(), "python");
  const app = editorApp(doc, {}, "python");
  assert.equal(doc.getLanguage(), "python");
  const h = harness(app);
  h.assertText("print");
});

test("CodeEditor language set after construction keeps spans correct through edit, undo and setText", () => {
  // `Document`'s constructor forwards its own `language` straight through
  // to `CodeEditorHandle::new`, which attaches `Syntax` at construction --
  // `EditorWidget`'s own sync then keeps it correct on every edit. A
  // language set *after* construction (the only way `CodeEditor`'s
  // declarative `language` option ever sets one, since by the time a
  // render sees it `doc` already exists) instead goes through
  // `CodeEditorHandle::setLanguage`'s own `document_mut` + `attach_syntax`
  // path -- untested by the above. This exercises typing, `u` undo and
  // `setText` afterwards and checks every span against a theme colour, the
  // same way a from-scratch parse of the same text would classify it.
  const doc = new Document("x = 1", "vim");
  let app = editorApp(doc, {}, "python");
  assert.equal(doc.getLanguage(), "python");
  let h = harness(app);

  const keywordFg = themeColor(app, "accent_fg");
  const stringFg = themeColor(app, "match_fg");

  // Typing a keyword in front of the existing text: the incremental
  // reparse after the edit must classify it, not just the text that was
  // there at `attach_syntax` time.
  h.focus("ed");
  h.press("i");
  h.type("import os; ");
  h.press("Escape");
  assert.equal(doc.getText(), "import os; x = 1");
  app = editorApp(doc, {}, "python");
  h = harness(app);
  const [ix, iy] = locateText(h.qui, "import");
  assert.deepEqual(h.qui.cellColors(ix, iy)[0], keywordFg);

  // `u` undo reverts the whole typed insertion in one step -- the
  // restored snapshot's spans must come from a fresh parse of the
  // reverted text, not anything the typed-in tree computed. A fresh
  // harness needs its own focus event: `editorApp`'s `onEvent` closure
  // reads its own `app._focusedId`, not the previous `App`'s.
  h.focus("ed");
  h.press("u");
  assert.equal(doc.getText(), "x = 1");
  app = editorApp(doc, {}, "python");
  h = harness(app);
  assert.ok(!h.screen().includes("import"));
  // The reverted text's own `x` is plain -- neither keyword- nor
  // string-coloured. A span the typed-in tree computed for `import`
  // surviving the undo (rather than a fresh from-scratch parse of the
  // reverted text) would otherwise be invisible to a screen-text-only
  // check.
  const [xx, xy] = locateText(h.qui, "x");
  const plainFg = h.qui.cellColors(xx, xy)[0];
  assert.notDeepEqual(plainFg, keywordFg);
  assert.notDeepEqual(plainFg, stringFg);

  // `setText` replaces the whole buffer in one step -- same requirement,
  // for a document whose language was attached after construction rather
  // than passed to `Document`'s own constructor.
  doc.setText('greeting = "hi"');
  app = editorApp(doc, {}, "python");
  h = harness(app);
  const [gx, gy] = locateText(h.qui, '"hi"');
  assert.deepEqual(h.qui.cellColors(gx, gy)[0], stringFg);
});
