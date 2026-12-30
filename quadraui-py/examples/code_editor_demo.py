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

    maturin develop
    python quadraui-py/examples/code_editor_demo.py --tui      # a real terminal
    python quadraui-py/examples/code_editor_demo.py --native   # a native window
    python quadraui-py/examples/code_editor_demo.py            # headless smoke run
"""

import sys
from typing import Any, Dict, List, Literal

from quadraui.app import App, CodeEditor, Column, Document, Node, Text

Keymap = Literal["vim", "vscode"]

doc = Document('fn main() {\n    println!("hi");\n}\n', "vim")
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


def view() -> Node:
    return Column(
        CodeEditor(
            doc,
            id="ed",
            keymap=keymap,
            on_mode_changed=on_mode_changed,
            on_command=on_command,
            on_selection_change=on_selection_change,
        ),
        Text(f"{status}   Alt-M: keymap={keymap}   Ctrl-Q: quit", id="status"),
    )


def on_event(event: Any) -> bool:
    global keymap
    press = event.get("KeyPressed") if isinstance(event, dict) else None
    if press is None:
        return app._focused_id == "ed" and doc.handle_key(event)
    char = press["key"].get("Char", "").lower()
    if char == "m" and press["modifiers"].get("alt"):
        keymap = "vscode" if keymap == "vim" else "vim"
        return True
    if char == "q" and press["modifiers"].get("ctrl"):
        app.quit()
        return True
    return app._focused_id == "ed" and doc.handle_key(event)


app = App(60, 16, view=view, on_event=on_event)

flags = set(sys.argv[1:])
if "--tui" in flags:
    app.run_tui()
elif "--native" in flags:
    app.run_native(title="quadraui code editor")
else:
    app.step()
    print(app.screen())
