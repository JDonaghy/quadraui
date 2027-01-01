//! Backend-agnostic app code for the rect-anchored context menu demo
//! ([`tui_context_menu_anchor`]).
//!
//! Two one-row trigger buttons, "Top" flush against the viewport's top
//! row and "Bottom" flush against its last row, each open a
//! [`ContextMenuController::open_at`] menu anchored to their own bounds
//! with [`ContextMenuPlacement::Below`]. "Top" has room underneath and
//! stays `Below`; "Bottom" has none and auto-flips `Above`. Either way
//! the popup's painted border ring sits flush against the trigger's own
//! edge rather than covering it.
//!
//! Controls:
//! - click a trigger    open its menu
//! - Escape              dismiss the open menu
//! - q                   quit

use quadraui::DrawsPrimitives;
use quadraui::{
    AppLogic, Backend, Button, ButtonHit, ContextMenu, ContextMenuController, ContextMenuItem,
    ContextMenuOutcome, ContextMenuPlacement, Key, NamedKey, Reaction, Rect, StyledText, UiEvent,
    WidgetId,
};

const TRIGGER_WIDTH: f32 = 12.0;

pub struct ContextMenuAnchorDemo {
    ctx_menu: ContextMenuController,
    last_action: Option<String>,
}

impl Default for ContextMenuAnchorDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl ContextMenuAnchorDemo {
    pub fn new() -> Self {
        Self {
            ctx_menu: ContextMenuController::new(),
            last_action: None,
        }
    }

    /// The "Top" trigger's own bounds: one row, flush against the
    /// viewport's top edge — plenty of room underneath for `Below`
    /// placement to stay put.
    fn top_trigger_rect(backend: &dyn Backend) -> Rect {
        let lh = backend.line_height();
        Rect::new(0.0, 0.0, TRIGGER_WIDTH, lh)
    }

    /// The "Bottom" trigger's own bounds: one row, flush against the
    /// viewport's bottom edge — no room underneath, so `Below` placement
    /// must auto-flip `Above`.
    fn bottom_trigger_rect(backend: &dyn Backend) -> Rect {
        let viewport = backend.viewport();
        let lh = backend.line_height();
        Rect::new(0.0, viewport.height - lh, TRIGGER_WIDTH, lh)
    }

    fn trigger_button(id: &str, label: &str) -> Button {
        Button::new(WidgetId::new(id), label)
    }

    fn build_menu(id: &str) -> ContextMenu {
        ContextMenu {
            id: WidgetId::new(id),
            items: vec![
                action_item("anchor.cut", "Cut"),
                action_item("anchor.copy", "Copy"),
                action_item("anchor.paste", "Paste"),
            ],
            selected_idx: 0,
            bg: None,
            placement: ContextMenuPlacement::Below,
            glyphs: Default::default(),
        }
    }
}

fn action_item(id: &str, label: &str) -> ContextMenuItem {
    ContextMenuItem {
        id: Some(WidgetId::new(id)),
        label: StyledText::plain(label),
        ..Default::default()
    }
}

impl AppLogic for ContextMenuAnchorDemo {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let top_rect = Self::top_trigger_rect(backend);
        let bottom_rect = Self::bottom_trigger_rect(backend);
        let _ = backend.draw_primitive(top_rect, &Self::trigger_button("anchor:top", "Top"));
        let _ = backend.draw_primitive(
            bottom_rect,
            &Self::trigger_button("anchor:bottom", "Bottom"),
        );

        // Layer the painted context menu (if one is open) above
        // everything else, per `ContextMenuController`'s contract.
        self.ctx_menu.render(backend);
    }

    fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
        match self.ctx_menu.handle(&event, backend) {
            ContextMenuOutcome::Event(UiEvent::ContextMenuItemActivated(id)) => {
                self.last_action = Some(id.as_str().to_string());
                return Reaction::Redraw;
            }
            ContextMenuOutcome::Event(_) => return Reaction::Redraw,
            ContextMenuOutcome::Consumed => return Reaction::Redraw,
            ContextMenuOutcome::Ignored => {}
        }

        match event {
            UiEvent::MouseDown { position, .. } => {
                let top_rect = Self::top_trigger_rect(backend);
                let bottom_rect = Self::bottom_trigger_rect(backend);
                let top_layout =
                    backend.layout_primitive(top_rect, &Self::trigger_button("anchor:top", "Top"));
                if top_layout.hit_test(position) == ButtonHit::Body {
                    self.ctx_menu
                        .open_at(Self::build_menu("anchor-menu-top"), top_rect, backend);
                    return Reaction::Redraw;
                }
                let bottom_layout = backend.layout_primitive(
                    bottom_rect,
                    &Self::trigger_button("anchor:bottom", "Bottom"),
                );
                if bottom_layout.hit_test(position) == ButtonHit::Body {
                    self.ctx_menu.open_at(
                        Self::build_menu("anchor-menu-bottom"),
                        bottom_rect,
                        backend,
                    );
                    return Reaction::Redraw;
                }
                Reaction::Continue
            }
            UiEvent::KeyPressed { key, .. } => match key {
                Key::Char('q') => Reaction::Exit,
                Key::Named(NamedKey::Escape) => Reaction::Exit,
                _ => Reaction::Continue,
            },
            _ => Reaction::Continue,
        }
    }
}
