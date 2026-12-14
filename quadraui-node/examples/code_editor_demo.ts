// "Any app, few lines": a real vim-keys text editor via `CodeEditor`/
// `Document`. Alt-M swaps vim/VS Code keys; `:w` shows the command event
// fired instead of saving (there's nothing to save here). Ctrl-Q quits.
//
//     node examples/code_editor_demo.ts --tui      # a real terminal
//     node examples/code_editor_demo.ts --native   # a native window
//     node examples/code_editor_demo.ts            # headless smoke run

// A module (not a script), so `App`/`Document`/`Text` below get their own
// file scope instead of colliding with `hot_reload_demo.ts`'s own `App` or
// lib.dom.d.ts's ambient `Document`/`Text`. `export type {}` rather than
// `export {}`: a type-only export has no runtime footprint at all, so
// Node's own type-stripping (this file runs as plain `node
// examples/code_editor_demo.ts`, no build step) erases it completely --
// `export {}` is a real (if empty) value-level export and survives
// stripping, which broke running this file directly under Node's
// CommonJS loader (no literal `export` token may remain in stripped
// output for that to work).
export type {};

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

const flags = new Set(process.argv.slice(2));
if (flags.has("--tui")) {
  app.runTui();
} else if (flags.has("--native")) {
  app.runNative("quadraui code editor");
} else {
  app.step();
  console.log(app.screen());
}
