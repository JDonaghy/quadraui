//! A Rust host embedding `quadraui-lua`: loads a Lua script and runs it as
//! a whole TUI app through quadraui's own [`quadraui::tui::run`].
//!
//! This is the second proof that `quadraui-lua`'s `LuaUiHost` boundary is
//! generic, not vimcode-specific: the host owns the loop, the window and
//! the placement (four fixed bands plus an overlay dialog); `hello.lua`
//! only builds widget descriptors and reacts to the events they report.
//!
//! ```sh
//! cargo run -p quadraui-lua --example host -- quadraui-lua/examples/hello.lua
//! ```
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use mlua::{Lua, RegistryKey};
use quadraui::primitive::DynWidget;
use quadraui::{
    AppLogic, Backend, DrawsPrimitives, FrameTree, Key, MessageDialog, MessageDialogButton,
    MessageDialogOptions, NamedKey, Reaction, Rect, UiEvent, WidgetId,
};
use quadraui_lua::{LuaUi, LuaUiHost};

/// The four retained widgets `hello.lua` builds, addressed by the ids it
/// names them with.
const MENU_ID: &str = "menu";
const LIST_ID: &str = "files";
const TABLE_ID: &str = "details";
const STATUS_ID: &str = "status";
const DIALOG_ID: &str = "message_dialog";

/// This example's [`LuaUiHost`]: a redraw flag the script's own
/// mutations set, and a stderr report for whatever a callback couldn't
/// handle itself. `schedule_callback` has nothing to defer to -- this
/// host runs no timer or idle task of its own -- so it is a no-op, same
/// as every host in this crate's own tests.
struct Host {
    repaint: Rc<Cell<bool>>,
}

impl LuaUiHost for Host {
    fn request_repaint(&self) {
        self.repaint.set(true);
    }

    fn report_error(&self, message: &str) {
        eprintln!("hello.lua: {message}");
    }

    fn schedule_callback(&self, _callback: RegistryKey) {}
}

/// The example app: a fixed top-to-bottom band layout (menu bar, a
/// list/table split body, status bar) plus a dialog overlay the script
/// asks for but never places itself -- the one piece of placement this
/// host keeps for its own, per `LuaUiHost`'s doc.
pub struct HelloApp {
    ui: LuaUi,
    repaint: Rc<Cell<bool>>,
    dialog: Rc<RefCell<Option<MessageDialog>>>,
    /// The last frame's viewport, read back by `frame_tree` -- which
    /// gets no backend of its own to ask.
    viewport: Cell<(f32, f32)>,
}

impl HelloApp {
    /// Builds the app from a Lua chunk's source text -- a file's contents
    /// for `main`'s own use below, or `include_str!("hello.lua")` for a
    /// test that wants the exact script `cargo run` loads.
    pub fn new(script: &str) -> mlua::Result<Self> {
        let repaint = Rc::new(Cell::new(true));
        let dialog: Rc<RefCell<Option<MessageDialog>>> = Rc::new(RefCell::new(None));
        let host: Rc<dyn LuaUiHost> = Rc::new(Host {
            repaint: Rc::clone(&repaint),
        });
        let ui = LuaUi::new(host)?;
        install_dialog_api(ui.lua(), Rc::clone(&dialog), Rc::clone(&repaint))?;
        ui.lua().load(script).exec()?;
        Ok(Self {
            ui,
            repaint,
            dialog,
            viewport: Cell::new((0.0, 0.0)),
        })
    }

    /// The current retained descriptor for `id`, decoded into a real
    /// widget through the same registry every kind in `widget_kinds!`
    /// decodes through -- re-read fresh every call, the same cost
    /// `render()` and `frame_tree()` already pay for every other widget
    /// in this crate.
    fn decode(&self, id: &str) -> Option<Box<dyn DynWidget>> {
        let (kind, value) = self.ui.widget(WidgetId::new(id))?;
        quadraui::decode_widget(&kind, value).ok()
    }

    /// This frame's band rects: a one-row menu bar, a one-row status
    /// bar, and the list/table split in between.
    fn bands(width: f32, height: f32) -> [(&'static str, Rect); 4] {
        let band = 1.0_f32.min(height);
        let body_height = (height - 2.0 * band).max(0.0);
        let list_width = (width * 0.3).floor().max(0.0);
        let table_width = (width - list_width).max(0.0);
        [
            (MENU_ID, Rect::new(0.0, 0.0, width, band)),
            (LIST_ID, Rect::new(0.0, band, list_width, body_height)),
            (
                TABLE_ID,
                Rect::new(list_width, band, table_width, body_height),
            ),
            (STATUS_ID, Rect::new(0.0, band + body_height, width, band)),
        ]
    }
}

/// Installs the example-only `app.show_dialog(title, body)` global:
/// `hello.lua`'s way of asking this host to open the one widget it never
/// builds through `ui.widget` itself. Closing it (`MessageDialogResolved`)
/// is this host's own job too -- see [`HelloApp::handle`].
fn install_dialog_api(
    lua: &Lua,
    dialog: Rc<RefCell<Option<MessageDialog>>>,
    repaint: Rc<Cell<bool>>,
) -> mlua::Result<()> {
    let app = lua.create_table()?;
    let show_dialog = lua.create_function(move |_, (title, body): (String, String)| {
        *dialog.borrow_mut() = Some(MessageDialog::new(MessageDialogOptions {
            title,
            body,
            buttons: vec![MessageDialogButton {
                id: WidgetId::new("dialog:ok"),
                label: "OK".to_string(),
                is_default: true,
                is_cancel: true,
                spec: None,
            }],
            severity: None,
        }));
        repaint.set(true);
        Ok(())
    })?;
    app.set("show_dialog", show_dialog)?;
    lua.globals().set("app", app)?;
    Ok(())
}

impl AppLogic for HelloApp {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let viewport = backend.viewport();
        self.viewport.set((viewport.width, viewport.height));
        for (id, rect) in Self::bands(viewport.width, viewport.height) {
            if let Some(widget) = self.decode(id) {
                backend.draw_dyn(rect, widget.as_ref(), &());
            }
        }
        if let Some(dialog) = self.dialog.borrow().as_ref() {
            backend.draw_dyn(viewport.rect(), dialog, &());
        }
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        if matches!(
            event,
            UiEvent::KeyPressed {
                key: Key::Named(NamedKey::Escape) | Key::Char('q'),
                ..
            }
        ) {
            return Reaction::Exit;
        }
        if let UiEvent::MessageDialogResolved(_) = &event {
            *self.dialog.borrow_mut() = None;
            self.repaint.set(true);
        }
        let resized = matches!(event, UiEvent::WindowResized { .. });
        self.ui.dispatch_event(&event);
        if resized || self.repaint.replace(false) {
            Reaction::Redraw
        } else {
            Reaction::Continue
        }
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        let (width, height) = self.viewport.get();
        let mut tree = FrameTree::new();
        for (id, rect) in Self::bands(width, height) {
            if let Some(widget) = self.decode(id) {
                tree.push(WidgetId::new(id), rect, widget);
            }
        }
        if let Some(dialog) = self.dialog.borrow().clone() {
            let rect = Rect::new(0.0, 0.0, width, height);
            tree.push(WidgetId::new(DIALOG_ID), rect, Box::new(dialog));
        }
        tree
    }
}

fn main() -> Result<(), quadraui::RunError> {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "quadraui-lua/examples/hello.lua".to_string());
    let script =
        std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("reading {path}: {err}"));
    let app = HelloApp::new(&script).expect("hello.lua should load");
    quadraui::tui::run(app)
}
