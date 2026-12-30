//! `EditorWidget` embedded in a plain `AppLogic` host with no `View`/
//! `FrameTree` of its own: `render` paints the editor's own descriptor
//! through `Backend::draw_primitive`; `handle` routes every event
//! through `EditorWidget::handle_ui_event`. File/Open and File/Save are
//! this host's own job (`set_text`/`text`); Edit/Find drives `find` by
//! id, independent of the active keymap; View/Toggle runs `"keymap.toggle"`.

use quadraui::app::EditorWidget;
use quadraui::{
    AppLogic, AppMenu, AppMenuEvent, AppMenuState, Backend, Color, ContextMenuItem,
    DrawsPrimitives, Handled, Key, MenuDef, Reaction, Rect, StatusBar, StatusBarSegment,
    StyledText, UiEvent, WidgetId,
};

const SAMPLE_A: &str = "fn main() {\n    let greeting = \"hello\";\n}\n";
const SAMPLE_B: &str = "fn helper() -> i32 {\n    42\n}\n";
const FIND_PATTERN: &str = "e";

pub struct EditorEmbedApp {
    pub editor: EditorWidget,
    menu: AppMenu,
    menu_state: AppMenuState,
    showing_b: bool,
    status: String,
}

fn menu(id: &str, label: &str, items: Vec<ContextMenuItem>) -> MenuDef {
    MenuDef {
        id: WidgetId::new(id),
        label: label.into(),
        disabled: false,
        items,
    }
}

fn item(id: &str, label: &str) -> ContextMenuItem {
    let id = Some(WidgetId::new(id));
    ContextMenuItem {
        id,
        label: StyledText::plain(label),
        ..Default::default()
    }
}

impl EditorEmbedApp {
    pub fn new() -> Self {
        let file_items = vec![item("open", "Open"), item("save", "Save")];
        let edit_items = vec![item("find", "Find \"e\"")];
        let view_items = vec![item("keymap.toggle", "Toggle Vim/VS Code")];
        let menus = vec![
            menu("file", "&File", file_items),
            menu("edit", "&Edit", edit_items),
            menu("view", "&View", view_items),
        ];
        Self {
            editor: EditorWidget::vim("embed-editor", SAMPLE_A),
            menu: AppMenu::new(WidgetId::new("embed-menu"), menus),
            menu_state: AppMenuState::default(),
            showing_b: false,
            status: "Ctrl-Q quits".into(),
        }
    }

    fn editor_rect(backend: &dyn Backend) -> Rect {
        let vp = backend.viewport();
        let lh = backend.line_height();
        Rect::new(0.0, lh, vp.width, (vp.height - 2.0 * lh).max(0.0))
    }

    fn run_action(&mut self, id: &str) {
        match id {
            "open" => {
                self.showing_b = !self.showing_b;
                let text = if self.showing_b { SAMPLE_B } else { SAMPLE_A };
                self.editor.set_text(text);
                self.status = "opened".into();
            }
            "save" => self.status = format!("saved {} chars", self.editor.text().len()),
            "find" => {
                let found = self.editor.find(FIND_PATTERN, true);
                self.report_find(found);
            }
            "keymap.toggle" => {
                self.editor.run_command(id, &[]);
                self.status = format!("keymap: {}", self.editor.keymap_name());
            }
            _ => {}
        }
    }

    fn report_find(&mut self, found: bool) {
        let head = self.editor.selections().map(|s| s.primary().head);
        self.status = match head.filter(|_| found) {
            Some(p) => format!("found at {}:{}", p.line + 1, p.col + 1),
            None => format!("\"{FIND_PATTERN}\" not found"),
        };
    }
}

impl Default for EditorEmbedApp {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLogic for EditorEmbedApp {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let vp = backend.viewport();
        let lh = backend.line_height();
        let bar_rect = Rect::new(0.0, 0.0, vp.width, lh);
        // The bar paints first, the editor and status below it, and the
        // dropdown cascade (if any) last — it spatially overlaps the
        // editor, so it must land on top of that paint, not under it
        // (`AppMenu::render_dropdown`'s own doc).
        self.menu.build_menu_bar().present(backend, bar_rect);
        let rect = Self::editor_rect(backend);
        backend.draw_primitive(rect, &self.editor.descriptor(rect));
        let seg = StatusBarSegment {
            text: format!(" {} ", self.status),
            fg: Color::rgb(220, 220, 220),
            bg: Color::rgb(40, 40, 80),
            bold: false,
            action_id: None,
        };
        let status = StatusBar {
            id: WidgetId::new("embed-status"),
            left_segments: vec![seg],
            right_segments: vec![],
        };
        let status_rect = Rect::new(0.0, vp.height - lh, vp.width, lh);
        let _ = backend.draw_dyn(status_rect, &status, &());
        self.menu.render_dropdown(backend, bar_rect);
    }

    fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
        let vp = backend.viewport();
        let bar_rect = Rect::new(0.0, 0.0, vp.width, backend.line_height());
        match self
            .menu
            .handle_ui_event(&mut self.menu_state, &event, backend, bar_rect)
        {
            Handled::Event(AppMenuEvent::Activated(id)) => {
                self.run_action(id.as_str());
                return Reaction::Redraw;
            }
            Handled::Ignored => {}
            _ => return Reaction::Redraw,
        }
        let quit = matches!(&event,
            UiEvent::KeyPressed { key: Key::Char('q' | 'Q'), modifiers, .. } if modifiers.ctrl);
        if quit {
            return Reaction::Exit;
        }
        self.editor
            .handle_ui_event(&event, Self::editor_rect(backend), true);
        Reaction::Redraw
    }
}
