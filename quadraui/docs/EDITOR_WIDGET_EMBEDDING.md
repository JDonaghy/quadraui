# Embedding `EditorWidget`

[`EditorWidget`] wraps a `quadraui_editor::Editor` session with the app-layer
pieces every host needs: layout/paint through [`Primitive`], keyboard/mouse
routing, undo-grouped editing helpers (`cut`/`paste`/`replace`/…), and a
keymap-neutral find. This doc is the "how do I wire it up" companion to the
module's own doc comments (read those for the full method list); it covers
the four shapes an embedding host takes.

## In a `View` app

`EditorWidget::node` builds the `Node<Msg>` a [`View`] app's `view()` returns
like any other widget, wrapping every key/mouse/focus event the widget needs
in one `Msg` variant:

```rust,ignore
use quadraui::app::{EditorInput, EditorWidget};
use quadraui::prelude::*;

struct App {
    editor: EditorWidget,
}

#[derive(Clone, Debug)]
enum Msg {
    Editor(EditorInput),
}

impl View for App {
    type Msg = Msg;

    fn view(&self) -> Node<Msg> {
        column([self.editor.node(Msg::Editor)])
    }

    fn update(&mut self, msg: Msg) -> Command {
        let Msg::Editor(input) = msg;
        let effects = self.editor.update(input);
        // route `effects` (see "Your own `:` commands" below)
        Command::None
    }
}
```

The runtime resolves layout, hit-testing and focus once and feeds `update`
through the `Node`; the app never touches a `Rect` or a raw [`UiEvent`]
itself. `examples/common/editor_widget.rs` (`cargo run --example
tui_editor_widget --features tui`) is the full worked version: a status
line, F2/F3 bindings, a Rust-keyword highlighter, and ex `:`-command routing.

## In a plain `AppLogic` app

A host with no `View`/`FrameTree` — a [`ShellApp`] activity, or any
[`AppLogic`] that paints and routes by hand — has no `Node` to put the
editor in. [`EditorWidget::handle_ui_event`] is the one call it needs: hand
it the raw `UiEvent` your `AppLogic::handle` received and the `Rect` you
painted the editor at, and it returns the same effects `update` would have:

```rust,ignore
fn render(&self, backend: &mut dyn Backend, _area: ()) {
    let rect = self.editor_rect(backend);
    backend.draw_primitive(rect, &self.editor.descriptor(rect));
}

fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
    let rect = self.editor_rect(backend);
    let effects = self.editor.handle_ui_event(&event, rect, /* focused */ true);
    // route `effects` (see "Your own `:` commands" below)
    Reaction::Redraw
}
```

`handle_ui_event` resolves the same key/pointer translation `node()`
otherwise builds for you — it is not a second hit-testing path, just the
existing one made callable without a `Node`. Pass the exact `Rect` you
painted the editor's descriptor at; a host on a pixel-metric backend (GTK,
macOS, Win) that painted at a non-1:1 cell size calls
[`EditorWidget::handle_ui_event_at`] instead, with the same `cell_width`/
`line_height` it painted with.

`examples/common/editor_embed_demo.rs` (`cargo run --example
tui_editor_embed --features tui`) is the full worked version: a `File`/
`Edit`/`View` menu (built from [`quadraui::compose::AppMenu`], reused rather
than reimplemented — see *extend, don't fork*), `find` driven by id
independent of the active keymap, and a `keymap.toggle` menu binding routed
through [`EditorWidget::run_command`].

## Your own `:` commands

Every `:` line the built-in ex verbs (`:s`, `:g`, `:set`, …) don't recognise
surfaces unexecuted as `quadraui_text::Effect::HostCommand(name, args)` —
whether it came back from [`EditorWidget::update`]/[`EditorWidget::handle_ui_event`]'s
return value, or from a mapping that sends a command straight to the host
([`EditorWidget::take_host_commands`]). A `:w`, `:wq`, `:e foo`, or any
command name of your own choosing all take this path identically. Route both
sources the same way:

```rust,ignore
fn route_host_commands(&mut self, effects: Vec<quadraui_text::Effect>) {
    let from_update = effects.into_iter().filter_map(|effect| match effect {
        quadraui_text::Effect::HostCommand(name, args) => Some((name, args)),
        _ => None,
    });
    for (name, args) in from_update.chain(self.editor.take_host_commands()) {
        match name.as_str() {
            "w" | "wq" => self.save(),
            "q" | "q!" => self.quit(),
            // any plugin-defined `:` command your app wants goes here
            _ => {
                // not one of ours — offer it to the keymap toggle machinery
                self.editor.apply_keymap_command(&name, &args);
            }
        }
    }
}
```

[`EditorWidget::apply_keymap_command`] only ever recognises
`keymap.toggle`/`keymap.set`/`keymap.query` (the `:set keymap=…` family); it
returns `None` for anything else, so falling through to it for an
unrecognised command id is safe — it is a no-op, not a silent swallow of a
command you meant to handle. An app that wants fewer built-in ex verbs in
the first place (a small command box accepting only `:w`/`:q`) shrinks the
active set at the `quadraui_editor::ex::ExState` level; see that crate's ex
module doc.

## Host-owned save

`EditorWidget` never reads or writes a file: saving is always the host's
job, exactly as opening a buffer is. [`EditorWidget::text`] returns the
document's current contents as a `String`; hand that to whatever file I/O
or network call your app already has. There is no `EditorWidget::save`
method to call instead, and no widget state that tracks a file path or a
dirty flag — an app that wants either keeps it itself (as
`examples/common/editor_embed_demo.rs`'s `"save"` menu action does, reading
`self.editor.text()` on demand rather than caching it):

```rust,ignore
fn save_to(&self, path: &std::path::Path) -> std::io::Result<()> {
    std::fs::write(path, self.editor.text())
}
```

Opening a new buffer is the same shape in reverse:
[`EditorWidget::set_text`] replaces the document wholesale (not an undo
step — it is meant for "load a different file", not an edit).

[`EditorWidget`]: ../src/app/editor/mod.rs
[`EditorWidget::handle_ui_event`]: ../src/app/editor/mod.rs
[`EditorWidget::handle_ui_event_at`]: ../src/app/editor/mod.rs
[`EditorWidget::run_command`]: ../src/app/editor/mod.rs
[`EditorWidget::take_host_commands`]: ../src/app/editor/mod.rs
[`EditorWidget::apply_keymap_command`]: ../src/app/editor/mod.rs
[`EditorWidget::text`]: ../src/app/editor/mod.rs
[`EditorWidget::set_text`]: ../src/app/editor/mod.rs
[`Primitive`]: ../src/primitive.rs
[`View`]: ../src/app/view.rs
[`ShellApp`]: ../src/shell.rs
[`AppLogic`]: ../src/runner.rs
[`UiEvent`]: ../src/event.rs
