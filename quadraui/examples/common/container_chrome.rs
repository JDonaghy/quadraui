//! Backend-agnostic app code for the `Container::chrome` example
//! ([`tui_container_chrome`] / [`gtk_container_chrome`]).
//!
//! Four tiles side by side, one per [`Chrome`] variant
//! (`None`/`Fill`/`Frame`/`Group`), each a small `Column` holding a
//! caption and a line of body text. `s` toggles `selected` on the
//! `Frame` tile, so its chrome repaints with the theme's selection
//! colours — the rounded highlight a selected card reads by.
//!
//! - s        toggle the Frame tile's `selected` flag
//! - q / Esc  quit

use quadraui::primitives::container::{Child, Chrome, Container, Flow};
use quadraui::{
    AppLogic, Backend, DrawsPrimitives, Key, NamedKey, Reaction, Rect, TextDisplay,
    TextDisplayLine, UiEvent, WidgetId,
};

pub struct ContainerChromeDemo {
    frame_selected: bool,
}

impl ContainerChromeDemo {
    pub fn new() -> Self {
        Self {
            frame_selected: false,
        }
    }

    fn tile(&self, id: &str, chrome: Chrome, body: &str) -> Container {
        let caption = match &chrome {
            Chrome::None => "None",
            Chrome::Fill => "Fill",
            Chrome::Frame => "Frame",
            Chrome::Group { .. } => "Group",
            _ => "Chrome",
        };
        let selected = id == "frame" && self.frame_selected;
        Container::new(WidgetId::new(id), Flow::Column)
            .with_chrome(chrome)
            .with_selected(selected)
            .with_children([Child::new(text(caption)), Child::new(text(body))])
    }

    fn root(&self) -> Container {
        Container::new(WidgetId::new("root"), Flow::Row).with_children([
            Child::new(self.tile("none", Chrome::None, "no chrome")),
            Child::new(self.tile("fill", Chrome::Fill, "flat fill")),
            Child::new(self.tile("frame", Chrome::Frame, "bordered")),
            Child::new(self.tile(
                "group",
                Chrome::Group {
                    caption: "Settings".into(),
                },
                "captioned",
            )),
        ])
    }
}

fn text(s: &str) -> TextDisplay {
    let mut display = TextDisplay::new(WidgetId::new(format!("text:{s}")));
    display.lines = vec![TextDisplayLine::plain(s)];
    display
}

impl Default for ContainerChromeDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLogic for ContainerChromeDemo {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let viewport = backend.viewport();
        let lh = backend.line_height();
        let margin = lh;
        let rect = Rect::new(
            margin,
            margin,
            viewport.width - margin * 2.0,
            viewport.height - margin * 2.0,
        );
        let _ = backend.draw_primitive(rect, &self.root());
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        match event {
            UiEvent::KeyPressed {
                key: Key::Char('q'),
                ..
            }
            | UiEvent::KeyPressed {
                key: Key::Named(NamedKey::Escape),
                ..
            } => Reaction::Exit,
            UiEvent::KeyPressed {
                key: Key::Char('s'),
                ..
            } => {
                self.frame_selected = !self.frame_selected;
                Reaction::Redraw
            }
            UiEvent::WindowResized { .. } => Reaction::Redraw,
            _ => Reaction::Continue,
        }
    }
}
