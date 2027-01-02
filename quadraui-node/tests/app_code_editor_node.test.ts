// Black-box coverage for the app layer's `CodeEditor`/`Document`, driven
// through `@quadraui/node/testing`'s harness: a real `EditorWidget` session
// (vim keys, undo, the built-in `:` command line) behind the same "editor"
// wire leaf `Editor()` already renders.

const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

const { App, CodeEditor, Column, Document, Menu, MenuBar, MenuItem, MenuSeparator } = require("@quadraui/node/app");
const { CodeEditorHandle } = require("@quadraui/node");
const { harness } = require("@quadraui/node/testing");

// One case list, shared verbatim with `quadraui-py`'s
// `test_app_code_editor.py` -- see that fixture's own `_comment` for the
// shape. Keeping the wire-contract cases (lean `edits`/`version`,
// `includeText`/`text: null`) in one file means a future change to
// `CodeEditorHandle::handle_event`'s result shape can't drift between the
// two bindings' tests without this file (and its Python twin) failing.
const HANDLE_EVENT_CASES: Array<{
  name: string;
  initial_text: string;
  keymap: string;
  include_text: boolean;
  events: unknown[];
  expect: Record<string, unknown>;
}> = JSON.parse(
  fs.readFileSync(
    path.join(__dirname, "..", "..", "quadraui-binding-core", "tests", "fixtures", "code_editor_handle_event_cases.json"),
    "utf8",
  ),
).cases;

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

// A completion popup's "accept" shape end to end: `wordAtCursor` finds the
// typed prefix, `replaceRange` swaps it for the chosen item's full text in
// one undo step, with the caret landing right after it -- in place of
// synthesizing one Backspace key event per prefix character and a separate
// `paste` (the `db_client_app` examples' own completion code).
test("Document wordAtCursor and replaceRange complete a prefix in one undo step", () => {
  const doc = new Document("foo.ba", "vscode");
  doc.handleKey({
    Editor: [
      "ed",
      {
        Pointer: {
          hit: { BufferPos: { line: 0, col: 6 } },
          col: 6,
          kind: { Down: "Left" },
          mods: {},
        },
      },
    ],
  });

  const word = doc.wordAtCursor();
  assert.deepEqual(word, { prefix: "ba", start: 4 });

  assert.equal(doc.replaceRange(word.start, doc.getCursorOffset(), "bar_method"), true);
  assert.equal(doc.getText(), "foo.bar_method");
  assert.equal(doc.getCursorOffset(), 14, "the caret lands right after the inserted text");

  assert.equal(doc.undo(), true);
  assert.equal(doc.getText(), "foo.ba", "one undo restores the whole completion");
});

test("Document replaceRange clamps out-of-range offsets instead of throwing", () => {
  const doc = new Document("hi", "vim");
  assert.equal(doc.replaceRange(0, 9999, "bye"), true);
  assert.equal(doc.getText(), "bye");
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

for (const testCase of HANDLE_EVENT_CASES) {
  test(`CodeEditor handleEvent shared case: ${testCase.name}`, () => {
    const handle = new CodeEditorHandle(testCase.initial_text, testCase.keymap, null, null, true);
    let result: any;
    for (const event of testCase.events) {
      result = handle.handleEvent(event, testCase.include_text);
    }
    const expect = testCase.expect;
    if ("consumed" in expect) {
      assert.equal(result.consumed, expect.consumed, JSON.stringify(result));
    }
    if ("text_changed" in expect) {
      assert.equal(result.textChanged, expect.text_changed, JSON.stringify(result));
    }
    if ("text_is_none" in expect) {
      assert.equal(result.text === null, expect.text_is_none, JSON.stringify(result));
    }
    if ("text" in expect) {
      assert.equal(result.text, expect.text, JSON.stringify(result));
    }
    if ("version" in expect) {
      assert.equal(result.version, expect.version, JSON.stringify(result));
    }
    if ("edits" in expect) {
      assert.deepEqual(result.edits, expect.edits, JSON.stringify(result));
    }
    if ("edits_complete" in expect) {
      assert.equal(result.editsComplete, expect.edits_complete, JSON.stringify(result));
    }
    if ("selection" in expect) {
      assert.deepEqual(result.selection, expect.selection, JSON.stringify(result));
    }
  });
}

function editorAppNoGutter(doc: InstanceType<typeof Document>) {
  const app: any = new App(40, 10, {
    view: () => Column([CodeEditor(doc, { id: "ed", keymap: "vscode" })]),
    onEvent: (e: unknown) => app._focusedId === "ed" && doc.handleKey(e),
  });
  return app;
}

test("CodeEditor mouse press places the cursor through the real app harness", () => {
  // End-to-end (not the raw CodeEditorHandle shared cases above): a real
  // click, routed through the app's own generic native-leaf pointer
  // routing exactly like a user's mouse would, places the cursor --
  // proving `Document.handleKey`'s `app._focusedId === "ed"` gate covers
  // a mouse press too, with no extra wiring.
  const doc = new Document("hello world", "vscode", undefined, "linear", false);
  const h = harness(editorAppNoGutter(doc));
  h.clickAt(2, 0);
  assert.deepEqual(doc.getSelection(), { anchor: { line: 0, col: 2 }, head: { line: 0, col: 2 } });
});

test("CodeEditor mouse drag extends the selection through the real app harness", () => {
  const doc = new Document("hello world", "vscode", undefined, "linear", false);
  const h = harness(editorAppNoGutter(doc));
  h.dragAt([0, 0], [10, 0]);
  assert.deepEqual(doc.getSelection(), { anchor: { line: 0, col: 0 }, head: { line: 0, col: 10 } });
});

test("CodeEditor double click selects the word through the real app harness", () => {
  const doc = new Document("hello world", "vscode", undefined, "linear", false);
  const h = harness(editorAppNoGutter(doc));
  h.doubleClickAt(1, 0);
  assert.deepEqual(doc.getSelection(), { anchor: { line: 0, col: 0 }, head: { line: 0, col: 5 } });
});

test("CodeEditor wheel scroll through the real app harness", () => {
  const lines = Array.from({ length: 40 }, (_, i) => `line${String(i).padStart(2, "0")}`);
  const doc = new Document(lines.join("\n"), "vscode", undefined, "linear", false);
  doc.setViewportSize(5, 40);
  const h = harness(editorAppNoGutter(doc));
  h.focus("ed");
  const scrollBefore = (doc._handle.descriptorJson() as Record<string, unknown>).scroll_top as number;
  h.scrollAt(2, 2, -1);
  const scrollAfter = (doc._handle.descriptorJson() as Record<string, unknown>).scroll_top as number;
  assert.ok(scrollAfter > scrollBefore, `${scrollAfter} vs ${scrollBefore}`);
});

test("Document setViewportSize feeds scroll-to-cursor the real rows", () => {
  // `Document.setViewportSize` (and `CodeEditor`'s `size` option) is the
  // host's way to tell the session its real rendered size -- without it
  // the session scrolls to keep the cursor visible within its own
  // pre-layout default, not the host's actual, possibly much smaller,
  // viewport. `G` (vim: go to the last line) forces a scroll-into-view; a
  // 5-row viewport must land much further down than the untouched
  // default does for the same jump.
  const lines = Array.from({ length: 50 }, (_, i) => `line${String(i).padStart(2, "0")}`);
  const text = lines.join("\n");

  const defaultDoc = new Document(text, "vim");
  const defaultApp = editorApp(defaultDoc);
  const defaultH = harness(defaultApp);
  defaultH.focus("ed");
  defaultH.press("G");
  const defaultScrollTop = (defaultDoc._handle.descriptorJson() as Record<string, unknown>).scroll_top as number;

  const narrowDoc = new Document(text, "vim");
  narrowDoc.setViewportSize(5, 40);
  const narrowApp = editorApp(narrowDoc);
  const narrowH = harness(narrowApp);
  narrowH.focus("ed");
  narrowH.press("G");
  const narrowScrollTop = (narrowDoc._handle.descriptorJson() as Record<string, unknown>).scroll_top as number;

  assert.ok(narrowScrollTop > defaultScrollTop, `${narrowScrollTop} vs ${defaultScrollTop}`);
  assert.ok(narrowScrollTop >= lines.length - 5);
});

test("CodeEditor size option drives the same viewport as setViewportSize", () => {
  const doc = new Document(
    Array.from({ length: 50 }, (_, i) => `line${String(i).padStart(2, "0")}`).join("\n"),
    "vim",
  );
  const app: any = new App(40, 10, {
    view: () => Column([CodeEditor(doc, { id: "ed", keymap: "vim", size: [5, 40] })]),
    onEvent: (e: unknown) => app._focusedId === "ed" && doc.handleKey(e),
  });
  const h = harness(app);
  h.focus("ed");
  h.press("G");
  const descriptor = doc._handle.descriptorJson() as Record<string, unknown>;
  assert.ok((descriptor.scroll_top as number) >= 45);
});

test("Document getWrap defaults off and setWrap marks continuation rows", () => {
  // `doc.getWrap()` is `false` until `setWrap(true)` -- once on, a line
  // longer than the narrow viewport produces a wrap-continuation row
  // (`EditorLine.isWrapContinuation`) instead of scrolling off the right
  // edge.
  const doc = new Document("one two three four five six seven eight nine ten", "vim", undefined, "linear", false);
  doc.setViewportSize(5, 10);
  assert.equal(doc.getWrap(), false);
  let lines = (doc._handle.descriptorJson() as Record<string, unknown>).lines as Record<string, unknown>[];
  assert.ok(!lines.some((line) => line.is_wrap_continuation), JSON.stringify(lines));

  doc.setWrap(true);
  assert.equal(doc.getWrap(), true);
  lines = (doc._handle.descriptorJson() as Record<string, unknown>).lines as Record<string, unknown>[];
  assert.ok(lines.some((line) => line.is_wrap_continuation), JSON.stringify(lines));
});

test("CodeEditor wrap option drives the same state as setWrap", () => {
  const doc = new Document("a long line that needs wrapping", "vim", undefined, "linear", false);
  doc.setViewportSize(5, 10);
  const app: any = new App(10, 5, {
    view: () => Column([CodeEditor(doc, { id: "ed", keymap: "vim", wrap: true })]),
    onEvent: () => false,
  });
  app.step();
  assert.equal(doc.getWrap(), true);
  const lines = (doc._handle.descriptorJson() as Record<string, unknown>).lines as Record<string, unknown>[];
  assert.ok(lines.some((line) => line.is_wrap_continuation), JSON.stringify(lines));
});

test("Document fold lifecycle hides and reveals lines on screen", () => {
  // `closeFold` hides its body from the rendered screen under the
  // always-visible header; `openFold` reveals it again; `foldAt` reports
  // the region only while it's closed.
  const doc = new Document("one\ntwo\nthree\nfour\nfive", "vim");
  assert.equal(doc.foldAt(0), null);

  doc.closeFold(0, 2);
  assert.deepEqual(doc.foldAt(0), { start: 0, end: 2 });
  let app = editorApp(doc);
  assert.ok(app.screenContains("one"));
  assert.ok(!app.screenContains("two"), app.screen());
  assert.ok(!app.screenContains("three"), app.screen());
  assert.ok(app.screenContains("four"));

  doc.openFold(0);
  assert.equal(doc.foldAt(0), null);
  app = editorApp(doc);
  assert.ok(app.screenContains("two"));
  assert.ok(app.screenContains("three"));
});

test("Document toggleFold closes then reopens a defined region", () => {
  const doc = new Document("one\ntwo\nthree\nfour", "vim");
  doc.defineFold(0, 2);
  assert.equal(doc.foldAt(0), null, "defined, not yet closed");

  assert.equal(doc.toggleFold(0), true);
  assert.deepEqual(doc.foldAt(0), { start: 0, end: 2 });

  assert.equal(doc.toggleFold(0), true);
  assert.equal(doc.foldAt(0), null);
});

test("Document diagnostic lifecycle round-trips and paints through the descriptor", () => {
  const doc = new Document("one\ntwo\nthree", "vim");
  assert.deepEqual(doc.getDiagnostics(), []);

  const id = doc.setDiagnostic(1, 0, 1, 3, "error", "boom");
  const diags = doc.getDiagnostics();
  assert.equal(diags.length, 1);
  assert.equal(diags[0].id, id);
  assert.deepEqual(diags[0].start, { line: 1, col: 0 });
  assert.deepEqual(diags[0].end, { line: 1, col: 3 });
  assert.equal(diags[0].severity, "error");
  assert.equal(diags[0].message, "boom");

  const descriptor = doc._handle.descriptorJson() as Record<string, unknown>;
  const lines = descriptor.lines as Record<string, unknown>[];
  assert.equal((lines[1].diagnostics as unknown[]).length, 1);

  assert.equal(doc.removeDiagnostic(id), true);
  assert.equal(doc.removeDiagnostic(id), false, "already removed");
  assert.deepEqual(doc.getDiagnostics(), []);

  doc.setDiagnostic(0, 0, 0, 1, "warning", "again");
  doc.clearDiagnostics();
  assert.deepEqual(doc.getDiagnostics(), []);
});

test("Document setDiagnostic throws for an unknown severity", () => {
  const doc = new Document("one", "vim");
  assert.throws(() => doc.setDiagnostic(0, 0, 0, 1, "catastrophic" as any, "oops"));
});

test("Document annotation lifecycle round-trips and paints as annotationRuns", () => {
  const doc = new Document("one\ntwo", "vim");
  assert.deepEqual(doc.getAnnotations(), []);

  const id = doc.setAnnotation(0, "// blame: alice");
  const annotations = doc.getAnnotations();
  assert.equal(annotations.length, 1);
  assert.equal(annotations[0].id, id);
  assert.equal(annotations[0].line, 0);
  assert.equal(annotations[0].text, "// blame: alice");

  const descriptor = doc._handle.descriptorJson() as Record<string, unknown>;
  const lines = descriptor.lines as Record<string, unknown>[];
  assert.equal((lines[0].annotation_runs as unknown[]).length, 1);
  assert.equal((lines[1].annotation_runs as unknown[]).length, 0);

  assert.equal(doc.removeAnnotation(id), true);
  assert.deepEqual(doc.getAnnotations(), []);

  doc.setAnnotation(1, "second");
  doc.clearAnnotations();
  assert.deepEqual(doc.getAnnotations(), []);
});

test("Document indentWidth round-trips and drives the descriptor's indent guides", () => {
  const doc = new Document("fn main() {\n        let x = 1;\n}", "vim");
  assert.equal(doc.getIndentWidth(), 0, "no guides by default");
  let descriptor = doc._handle.descriptorJson() as Record<string, unknown>;
  let lines = descriptor.lines as Record<string, unknown>[];
  assert.deepEqual(lines[1].indent_guides, []);

  doc.setIndentWidth(4);
  assert.equal(doc.getIndentWidth(), 4);
  descriptor = doc._handle.descriptorJson() as Record<string, unknown>;
  lines = descriptor.lines as Record<string, unknown>[];
  assert.deepEqual(lines[1].indent_guides, [4]);
});

test("CodeEditor indentWidth option drives the same state as setIndentWidth", () => {
  const doc = new Document("fn main() {\n        let x = 1;\n}", "vim");
  const app: any = new App(40, 10, {
    view: () => Column([CodeEditor(doc, { id: "ed", keymap: "vim", indentWidth: 4 })]),
    onEvent: () => false,
  });
  app.step();
  assert.equal(doc.getIndentWidth(), 4);
});

test("Document getBracketMatch reports the pair under the cursor", () => {
  const doc = new Document("fn main() {}", "vscode");
  assert.equal(doc.getBracketMatch(), null);
  doc.handleKey({
    Editor: [
      "ed",
      {
        Pointer: {
          hit: { BufferPos: { line: 0, col: 10 } },
          col: 10,
          kind: { Down: "Left" },
          mods: {},
        },
      },
    ],
  });
  assert.deepEqual(doc.getBracketMatch(), {
    open: { line: 0, col: 10 },
    close: { line: 0, col: 11 },
  });
});

test("CodeEditor Ctrl-F (the example app's own binding) opens search through the real app harness", () => {
  const doc = new Document("needle in a haystack", "vim");
  const app: any = new App(40, 10, {
    view: () => Column([CodeEditor(doc, { id: "ed", keymap: "vim" })]),
    onEvent: (e: unknown) => {
      const press = (e as Record<string, any>)?.KeyPressed;
      if (press?.key?.Char?.toLowerCase() === "f" && press.modifiers?.ctrl) {
        doc.openSearch(true);
        return true;
      }
      return app._focusedId === "ed" && doc.handleKey(e);
    },
  });
  const h = harness(app);
  h.focus("ed");
  assert.equal(doc.getPromptKind(), null);
  h.press("f", { ctrl: true });
  assert.equal(doc.getPromptKind(), "search_forward");
});

test("Document openAllFolds clears every closed region at once", () => {
  const doc = new Document("one\ntwo\nthree\nfour\nfive\nsix", "vim");
  doc.closeFold(0, 1);
  doc.closeFold(3, 5);
  doc.openAllFolds();
  assert.equal(doc.foldAt(0), null);
  assert.equal(doc.foldAt(3), null);
});

test(
  "Document openSearch/cancelPrompt open and close the search prompt with no key to synthesize, " +
    "and promptKind/promptInput/promptCursor track it",
  () => {
    const doc = new Document("one\ntwo", "vim");
    assert.equal(doc.getPromptKind(), null);
    assert.equal(doc.getPromptInput(), null);
    assert.equal(doc.getPromptCursor(), null);

    doc.openSearch(true);
    assert.equal(doc.getPromptKind(), "search_forward");
    assert.equal(doc.getPromptInput(), "");
    assert.equal(doc.getPromptCursor(), 0);

    doc.handleKey({ CharTyped: "o" });
    doc.handleKey({ CharTyped: "n" });
    assert.equal(doc.getPromptInput(), "on");
    assert.equal(doc.getPromptCursor(), 2);

    doc.cancelPrompt();
    assert.equal(doc.getPromptKind(), null, "cancel closes the prompt");
    assert.equal(doc.getPromptInput(), null);
    assert.equal(doc.getPromptCursor(), null);
  },
);

test("Document openSearch(false) opens the backward (?) kind", () => {
  const doc = new Document("one", "vim");
  doc.openSearch(false);
  assert.equal(doc.getPromptKind(), "search_backward");
});

test(
  "Document search opened through openSearch, typed via handleKey, then submitted with Enter, " +
    "jumps the cursor to the match and closes the prompt",
  () => {
    // Only the vim keymap's own grammar actually runs a submitted search
    // (`VsCodeKeymap`'s `submit_prompt` is a no-op); `openSearch`/
    // `cancelPrompt`/`getPromptKind`/`getPromptInput`/`getPromptCursor`
    // themselves track the same transient state under either keymap.
    const doc = new Document("foo bar foo", "vim");
    doc.openSearch(true);
    for (const c of "bar") {
      doc.handleKey({ CharTyped: c });
    }
    const consumed = doc.handleKey({
      KeyPressed: { key: { Named: "Enter" }, modifiers: {}, repeat: false },
    });
    assert.equal(consumed, true);
    assert.equal(doc.getPromptKind(), null, "submitting closes the prompt");
    assert.deepEqual(doc.getSelection(), {
      anchor: { line: 0, col: 4 },
      head: { line: 0, col: 4 },
    });
  },
);

/**
 * Every lowercase-leading method name in `column` (0-indexed, after the
 * leading `|`) of every data row of `docs/CODE_EDITOR_BINDING_PARITY.md`'s
 * table -- `quadraui-py`'s own test parses the same file for its own
 * column. A cell naming more than one method (`` `a` / `b` ``) contributes
 * both; a cell naming a constructor or free function (`` `Document()` ``,
 * `` `new Document()` ``, `` `CodeEditor(keymap=)` ``) contributes nothing
 * -- those aren't a `Document` instance method, so there is nothing on
 * `Document` to check them against (a free identifier starts uppercase, or
 * `new `, in every row this table has today).
 */
function parityTableMethodNames(column: number): string[] {
  const text = fs.readFileSync(
    path.join(__dirname, "..", "..", "docs", "CODE_EDITOR_BINDING_PARITY.md"),
    "utf8",
  );
  const names: string[] = [];
  for (const line of text.split("\n")) {
    if (!line.startsWith("|") || /^[-|: ]*$/.test(line)) {
      continue;
    }
    const cells = line
      .replace(/^\||\|$/g, "")
      .split("|")
      .map((c: string) => c.trim());
    if (cells.length <= column || cells[0].startsWith("`EditorWidget`")) {
      continue;
    }
    for (const rawPart of cells[column].split("/")) {
      const part = rawPart.trim().replace(/`/g, "").trim();
      if (part.startsWith("new ")) {
        continue;
      }
      const match = /^([A-Za-z_][A-Za-z0-9_]*)/.exec(part);
      if (match && /[a-z]/.test(match[1][0])) {
        names.push(match[1]);
      }
    }
  }
  return names;
}

test("CodeEditor binding parity table names a real method in both bindings", () => {
  const names = parityTableMethodNames(2);
  assert.ok(names.length > 0, "the parity table's Node column produced no method names to check");
  for (const name of names) {
    assert.equal(
      typeof (Document.prototype as any)[name],
      "function",
      `docs/CODE_EDITOR_BINDING_PARITY.md names Document.${name}, which doesn't exist`,
    );
  }
});

/**
 * Two `CodeEditor`s stacked in one column, `left` focused by id `"left"`
 * and `right` by `"right"`, each forwarding only its own focused events.
 */
function splitApp(
  left: InstanceType<typeof Document>,
  right: InstanceType<typeof Document>,
  rightReadOnly?: boolean,
) {
  const app: any = new App(40, 12, {
    view: () =>
      Column([
        CodeEditor(left, { id: "left", keymap: "vim" }),
        CodeEditor(right, { id: "right", keymap: "vim", readOnly: rightReadOnly }),
      ]),
    onEvent: (e: unknown) => {
      if (app._focusedId === "left") return left.handleKey(e);
      if (app._focusedId === "right") return right.handleKey(e);
      return false;
    },
  });
  return app;
}

function occurrences(haystack: string, needle: string): number {
  return haystack.split(needle).length - 1;
}

test("Document.share renders one buffer in two CodeEditors", () => {
  const doc = new Document("hello", "vim");
  const other = doc.share();
  assert.ok(doc.sharesDocumentWith(other));
  assert.ok(!doc.sharesDocumentWith(new Document("hello", "vim")));
  const app = splitApp(doc, other);
  const h = harness(app);
  h.focus("left");
  h.press("i");
  h.type("AB");
  assert.equal(other.getText(), "ABhello", "the shared document sees the left pane's edit");
  assert.equal(occurrences(h.screen(), "ABhello"), 2, h.screen());

  h.focus("right");
  h.press("x");
  // The left pane's insert at the right pane's cursor pushed that cursor
  // along with the text, so `x` there deletes the `h` after "AB".
  assert.equal(doc.getText(), "ABello", "an edit through the right pane lands in the left one too");
  assert.equal(occurrences(h.screen(), "ABello"), 2, h.screen());
  assert.equal(doc.getModeLabel(), "Insert");
  assert.notEqual(other.getModeLabel(), "Insert", "each pane keeps its own mode");
});

test("CodeEditor readOnly refuses typing but a shared sibling still edits", () => {
  const doc = new Document("hello", "vim");
  const viewer = doc.share();
  const app = splitApp(doc, viewer, true);
  const h = harness(app);
  h.focus("right");
  assert.ok(viewer.getReadOnly());
  assert.ok(!doc.getReadOnly());

  h.press("x");
  assert.equal(viewer.getText(), "hello", "x in a read-only pane deletes nothing");
  assert.ok(!viewer.paste("zz"));
  assert.ok(!viewer.undo());
  h.press("l");
  assert.deepEqual(viewer.getSelection().head, { line: 0, col: 1 }, "navigation still works");

  h.focus("left");
  h.press("x");
  assert.equal(doc.getText(), "ello");
  assert.equal(viewer.getText(), "ello", "the read-only pane shows the writable one's edit");

  viewer.setReadOnly(false);
  assert.ok(!viewer.getReadOnly());
  viewer.setText("loaded");
  assert.equal(doc.getText(), "loaded");
});

test("a read-only Document's handleEvent reports no text change", () => {
  const doc = new Document("hello", "vscode");
  doc.setReadOnly(true);
  const result = doc._handle.handleEvent(
    { KeyPressed: { key: { Char: "Z" }, modifiers: { shift: false, ctrl: false, alt: false, cmd: false }, repeat: false } },
    false,
  ) as Record<string, unknown>;
  assert.equal(result.consumed, true);
  assert.equal(result.textChanged, false);
  assert.deepEqual(result.edits, []);
  assert.ok(result.message);
  assert.equal(doc.getText(), "hello");
});

test("every public Document method has a CodeEditor binding parity table row", () => {
  const documented = new Set(parityTableMethodNames(2));
  const isMethod = (name: string) =>
    name !== "constructor" && typeof (Document.prototype as any)[name] === "function";
  const isPublic = (name: string) => !name.startsWith("_");
  const missing = Object.getOwnPropertyNames(Document.prototype)
    .filter((name) => isMethod(name) && isPublic(name) && !documented.has(name))
    .sort();
  assert.deepEqual(missing, [], `Document methods with no row in docs/CODE_EDITOR_BINDING_PARITY.md: ${missing}`);
});
