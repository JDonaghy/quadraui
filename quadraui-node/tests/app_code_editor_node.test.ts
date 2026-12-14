// Black-box coverage for the app layer's `CodeEditor`/`Document`, driven
// through `@quadraui/node/testing`'s harness: a real `EditorWidget` session
// (vim keys, undo, the built-in `:` command line) behind the same "editor"
// wire leaf `Editor()` already renders.

const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, CodeEditor, Column, Document } = require("@quadraui/node/app");
const { harness } = require("@quadraui/node/testing");

function editorApp(doc: InstanceType<typeof Document>, handlers: Record<string, unknown> = {}) {
  const app = new App(40, 10, {
    view: () => Column([CodeEditor(doc, { id: "ed", keymap: "vim", ...handlers })]),
    onEvent: (e: unknown) => app._focusedId === "ed" && doc.handleKey(e),
  });
  return app;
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
