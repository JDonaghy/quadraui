"""`Any app, few lines`: a real vim-keys text editor via `CodeEditor`/
`Document`. Alt-M swaps vim/VS Code keys; `:w` shows the command event
fired instead of saving (there's nothing to save here). Ctrl-Q quits.

    maturin develop
    python quadraui-py/examples/code_editor_demo.py --tui      # a real terminal
    python quadraui-py/examples/code_editor_demo.py --native   # a native window
    python quadraui-py/examples/code_editor_demo.py            # headless smoke run
"""

import sys

from quadraui.app import App, CodeEditor, Column, Document, Text

doc = Document('fn main() {\n    println!("hi");\n}\n', "vim")
state = {"keymap": "vim", "status": ""}


def on_mode_changed(mode):
    state["status"] = f"-- {mode} --"


def on_command(name, args):
    state["status"] = f":{name} {' '.join(args)} ran"


def view():
    return Column(
        CodeEditor(doc, id="ed", keymap=state["keymap"], on_mode_changed=on_mode_changed, on_command=on_command),
        Text(f"{state['status']}   Alt-M: keymap={state['keymap']}   Ctrl-Q: quit", id="status"),
    )


def on_event(event):
    press = event.get("KeyPressed") if isinstance(event, dict) else None
    char = press["key"].get("Char", "").lower() if press else None
    if char == "m" and press["modifiers"].get("alt"):
        state["keymap"] = "vscode" if state["keymap"] == "vim" else "vim"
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
