// "Any app, few lines": a real vim-keys text editor via `CodeEditor`/
// `Document`. Alt-M swaps vim/VS Code keys; `:w` shows the command event
// fired instead of saving (there's nothing to save here). Ctrl-Q quits.
//
//     node examples/code_editor_demo.ts

// A module (not a script), so `Document`/`Text` below shadow lib.dom.d.ts's
// ambient globals of the same name instead of colliding with them.
export {};

const { App, CodeEditor, Column, Document, Text } = require("@quadraui/node/app");

const doc = new Document('fn main() {\n    println!("hi");\n}\n', "vim");
const state = { keymap: "vim" as "vim" | "vscode", status: "" };

const app = new App(60, 16, {
  view: () =>
    Column([
      CodeEditor(doc, {
        id: "ed",
        keymap: state.keymap,
        onModeChanged: (mode: string) => (state.status = `-- ${mode} --`),
        onCommand: (name: string, args: string[]) => (state.status = `:${name} ${args.join(" ")} ran`),
      }),
      Text(`${state.status}   Alt-M: keymap=${state.keymap}   Ctrl-Q: quit`, { id: "status" }),
    ]),
  onEvent: (e: unknown) => {
    const press = (e as Record<string, any>)?.KeyPressed;
    const char = press?.key?.Char?.toLowerCase();
    if (char === "m" && press.modifiers?.alt) {
      state.keymap = state.keymap === "vim" ? "vscode" : "vim";
      return true;
    }
    if (char === "q" && press.modifiers?.ctrl) {
      app.stopLive();
      return true;
    }
    return app._focusedId === "ed" && doc.handleKey(e);
  },
});

app.runTui();
