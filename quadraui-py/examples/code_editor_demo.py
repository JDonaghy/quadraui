"""`Any app, few lines`: a real vim-keys text editor via `CodeEditor`/
`Document`. Alt-M swaps vim/VS Code keys; `:w` shows the command event
fired instead of saving (there's nothing to save here). Ctrl-Q quits.

A mouse press places the cursor, a drag extends the selection, a
double-click selects a word, and the wheel scrolls -- all through the
same `on_event` wiring the keyboard already uses (see `Document.handle_key`'s
own doc for why no extra gating is needed for them). The status line
echoes the current selection on every `on_selection_change`, so a click
or drag's effect is visible without a real mouse: `harness.click_at`/
`drag_at`/`double_click_at`/`scroll_at` drive the same path headlessly
(see `quadraui-py/tests/test_app_code_editor.py`'s own
`..._through_the_real_app_harness` cases).

Alt-W toggles line wrap (`doc.set_wrap`) -- the narrow window makes the
long comment line reflow onto a second screen row. Alt-F toggles the
fold (`doc.toggle_fold`, like vim's `za`) around the cursor's own line;
the `fn main` body starts pre-folded, so the first thing on screen is
its single collapsed header line.

A warning diagnostic (`doc.set_diagnostic`) sits on the `println!` call
from the start -- its squiggle and the line-number gutter's warning
glyph are visible once the fold above it opens. `doc.set_indent_width(4)`
turns on indent guides for every indented line; `doc.set_annotation`
leaves a blame-style inline note after `fn main`'s own header line.

Ctrl-F opens the built-in `/` search prompt via `doc.open_search(True)`
with no `/` key to synthesize -- the structured, non-key path a host's
own Find menu item would call. While a prompt is open the status line
shows its own glyph and typed-so-far text instead of the usual hints
(`doc.get_prompt_kind`/`get_prompt_input`), the same way typing a raw
`/` already would; typing a pattern and pressing Enter still runs the
real vim search and jumps to the match, and Escape cancels it.

Alt-P shows or hides a read-only preview pane under the editor: a second
`Document` from `doc.share()` on the very same buffer, rendered with
`CodeEditor(read_only=True)`. Whatever the main pane types appears there
at once; click into the preview to move its own cursor or search it, but
typing there changes nothing.

    maturin develop
    python quadraui-py/examples/code_editor_demo.py --tui      # a real terminal
    python quadraui-py/examples/code_editor_demo.py --native   # a native window
    python quadraui-py/examples/code_editor_demo.py            # headless smoke run
"""

import sys
from typing import Any, Dict, List, Literal

from quadraui.app import App, CodeEditor, Column, Document, Node, Text

Keymap = Literal["vim", "vscode"]

_PROMPT_GLYPHS = {"command": ":", "search_forward": "/", "search_backward": "?"}

doc = Document(
    'fn main() {\n    // a comment long enough to need wrapping in a narrow window\n    println!("hi");\n}\n',
    "vim",
)
doc.close_fold(0, 3)
doc.set_indent_width(4)
doc.set_annotation(0, "// alice, 2 days ago")
doc.set_diagnostic(2, 4, 2, 20, "warning", "unnecessary println")
preview = doc.share()
show_preview = False
keymap: Keymap = "vim"
status = ""


def on_mode_changed(mode: str) -> None:
    global status
    status = f"-- {mode} --"


def on_command(name: str, args: List[str]) -> None:
    global status
    status = f":{name} {' '.join(args)} ran"


def on_selection_change(selection: Dict[str, Any]) -> None:
    global status
    anchor, head = selection["anchor"], selection["head"]
    if anchor == head:
        status = f"cursor at {head['line']}:{head['col']}"
    else:
        status = f"selecting {anchor['line']}:{anchor['col']} -> {head['line']}:{head['col']}"


def status_line() -> str:
    """The prompt's own glyph and typed-so-far text while one is open
    (`doc.get_prompt_kind`/`get_prompt_input`) -- the structured
    introspection a host paints its own prompt UI from, mirroring the
    raw `/` keystroke's own effect -- or the usual hints otherwise."""
    kind = doc.get_prompt_kind()
    if kind is not None:
        return f" {_PROMPT_GLYPHS[kind]}{doc.get_prompt_input() or ''}"
    return (
        f"{status}   Alt-M: keymap={keymap}   Alt-W: wrap={doc.get_wrap()}   "
        f"Alt-F: fold   Alt-P: preview={show_preview}   Ctrl-F: find   Ctrl-Q: quit"
    )


def on_preview_mode_changed(mode: str) -> None:
    global status
    status = f"preview: -- {mode} --"


def view() -> Node:
    editor = CodeEditor(
        doc,
        id="ed",
        keymap=keymap,
        wrap=doc.get_wrap(),
        on_mode_changed=on_mode_changed,
        on_command=on_command,
        on_selection_change=on_selection_change,
    )
    if not show_preview:
        return Column(editor, Text(status_line(), id="status"))
    return Column(
        editor,
        CodeEditor(preview, id="preview", read_only=True, on_mode_changed=on_preview_mode_changed),
        Text(status_line(), id="status"),
    )


def forward(event: Any) -> bool:
    """Hands `event` to whichever pane has focus."""
    if app._focused_id == "preview" and show_preview:
        return preview.handle_key(event)
    return app._focused_id == "ed" and doc.handle_key(event)


def on_event(event: Any) -> bool:
    global keymap, show_preview
    press = event.get("KeyPressed") if isinstance(event, dict) else None
    if press is None:
        return forward(event)
    char = press["key"].get("Char", "").lower()
    if char == "m" and press["modifiers"].get("alt"):
        keymap = "vscode" if keymap == "vim" else "vim"
        return True
    if char == "w" and press["modifiers"].get("alt"):
        doc.set_wrap(not doc.get_wrap())
        return True
    if char == "f" and press["modifiers"].get("alt"):
        doc.toggle_fold(doc.get_selection()["head"]["line"])
        return True
    if char == "p" and press["modifiers"].get("alt"):
        show_preview = not show_preview
        return True
    if char == "f" and press["modifiers"].get("ctrl"):
        doc.open_search(True)
        return True
    if char == "q" and press["modifiers"].get("ctrl"):
        app.quit()
        return True
    return forward(event)


app = App(60, 16, view=view, on_event=on_event)

flags = set(sys.argv[1:])
if "--tui" in flags:
    app.run_tui()
elif "--native" in flags:
    app.run_native(title="quadraui code editor")
else:
    app.step()
    print(app.screen())
