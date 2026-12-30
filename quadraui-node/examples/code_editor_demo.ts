// "Any app, few lines": a real vim-keys text editor via `CodeEditor`/
// `Document`. Alt-M swaps vim/VS Code keys; `:w` shows the command event
// fired instead of saving (there's nothing to save here). Ctrl-Q quits.
//
// A mouse press places the cursor, a drag extends the selection, a
// double-click selects a word, and the wheel scrolls -- all through the
// same `onEvent` wiring the keyboard already uses (see `Document.handleKey`'s
// own doc for why no extra gating is needed for them). The status line
// echoes the current selection on every `onSelectionChange`, so a click
// or drag's effect is visible without a real mouse: `harness.clickAt`/
// `dragAt`/`doubleClickAt`/`scrollAt` drive the same path headlessly (see
// `quadraui-node/tests/app_code_editor_node.test.ts`'s own "through the
// real app harness" cases).
//
// Alt-W toggles line wrap (`doc.setWrap`) -- the narrow window makes the
// long comment line reflow onto a second screen row. Alt-F toggles the
// fold (`doc.toggleFold`, like vim's `za`) around the cursor's own line;
// the `fn main` body starts pre-folded, so the first thing on screen is
// its single collapsed header line.
//
// A warning diagnostic (`doc.setDiagnostic`) sits on the `println!` call
// from the start -- its squiggle and the line-number gutter's warning
// glyph are visible once the fold above it opens. `doc.setIndentWidth(4)`
// turns on indent guides for every indented line; `doc.setAnnotation`
// leaves a blame-style inline note after `fn main`'s own header line.
//
// Ctrl-F opens the built-in `/` search prompt via `doc.openSearch(true)`
// with no `/` key to synthesize -- the structured, non-key path a host's
// own Find menu item would call. While a prompt is open the status line
// shows its own glyph and typed-so-far text instead of the usual hints
// (`doc.getPromptKind`/`getPromptInput`), the same way typing a raw `/`
// already would; typing a pattern and pressing Enter still runs the real
// vim search and jumps to the match, and Escape cancels it.
//
// Alt-P shows or hides a read-only preview pane under the editor: a second
// `Document` from `doc.share()` on the very same buffer, rendered with
// `CodeEditor(preview, { readOnly: true })`. Whatever the main pane types
// appears there at once; click into the preview to move its own cursor or
// search it, but typing there changes nothing.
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

const doc = new Document(
  'fn main() {\n    // a comment long enough to need wrapping in a narrow window\n    println!("hi");\n}\n',
  "vim",
);
doc.closeFold(0, 3);
doc.setIndentWidth(4);
doc.setAnnotation(0, "// alice, 2 days ago");
doc.setDiagnostic(2, 4, 2, 20, "warning", "unnecessary println");
const preview = doc.share();
const state = { keymap: "vim" as "vim" | "vscode", status: "", showPreview: false };
const PROMPT_GLYPHS: Record<string, string> = { command: ":", search_forward: "/", search_backward: "?" };

function onSelectionChange(selection: { anchor: { line: number; col: number }; head: { line: number; col: number } }) {
  const { anchor, head } = selection;
  state.status =
    anchor.line === head.line && anchor.col === head.col
      ? `cursor at ${head.line}:${head.col}`
      : `selecting ${anchor.line}:${anchor.col} -> ${head.line}:${head.col}`;
}

/**
 * The prompt's own glyph and typed-so-far text while one is open
 * (`doc.getPromptKind`/`getPromptInput`) -- the structured introspection
 * a host paints its own prompt UI from, mirroring the raw `/` keystroke's
 * own effect -- or the usual hints otherwise.
 */
function statusLine(): string {
  const kind = doc.getPromptKind();
  if (kind !== null) {
    return ` ${PROMPT_GLYPHS[kind]}${doc.getPromptInput() ?? ""}`;
  }
  return `${state.status}   Alt-M: keymap=${state.keymap}   Alt-W: wrap=${doc.getWrap()}   Alt-F: fold   Alt-P: preview=${state.showPreview}   Ctrl-F: find   Ctrl-Q: quit`;
}

const app = new App(60, 16, {
  view: () =>
    Column([
      CodeEditor(doc, {
        id: "ed",
        keymap: state.keymap,
        wrap: doc.getWrap(),
        onModeChanged: (mode: string) => (state.status = `-- ${mode} --`),
        onCommand: (name: string, args: string[]) => (state.status = `:${name} ${args.join(" ")} ran`),
        onSelectionChange,
      }),
      ...(state.showPreview
        ? [
            CodeEditor(preview, {
              id: "preview",
              readOnly: true,
              onModeChanged: (mode: string) => (state.status = `preview: -- ${mode} --`),
            }),
          ]
        : []),
      Text(statusLine(), { id: "status" }),
    ]),
  onEvent: (e: unknown) => {
    const press = (e as Record<string, any>)?.KeyPressed;
    const char = press?.key?.Char?.toLowerCase();
    if (char === "m" && press.modifiers?.alt) {
      state.keymap = state.keymap === "vim" ? "vscode" : "vim";
      return true;
    }
    if (char === "w" && press.modifiers?.alt) {
      doc.setWrap(!doc.getWrap());
      return true;
    }
    if (char === "f" && press.modifiers?.alt) {
      doc.toggleFold(doc.getSelection().head.line);
      return true;
    }
    if (char === "p" && press.modifiers?.alt) {
      state.showPreview = !state.showPreview;
      return true;
    }
    if (char === "f" && press.modifiers?.ctrl) {
      doc.openSearch(true);
      return true;
    }
    if (char === "q" && press.modifiers?.ctrl) {
      app.stopLive();
      return true;
    }
    if (app._focusedId === "preview" && state.showPreview) {
      return preview.handleKey(e);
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
