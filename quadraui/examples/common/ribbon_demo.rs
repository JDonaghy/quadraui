//! `Ribbon` demo — a tab strip stacked over a per-tab toolbar.
//!
//! Three tabs (`Home` / `Insert` / `View`), each with its own toolbar
//! row. Clicking a tab switches which toolbar is visible; clicking a
//! toolbar button updates the status line below. Both the strip and the
//! toolbar are a single [`quadraui::Ribbon`] registered in
//! [`AppLogic::frame_tree`], so every click routes through the widget
//! contract and arrives as a plain `UiEvent::TabBar` / `UiEvent::Toolbar`.
//!
//! Controls:
//! - Click a tab            switch to its toolbar
//! - Click a toolbar button run that action (updates the status line)
//! - q / Esc                quit
//!
//! ```sh
//! cargo run --example tui_ribbon --features tui
//! ```

use std::cell::Cell;

use quadraui::{
    AppLogic, Backend, Color, DrawsPrimitives, FrameTree, Key, NamedKey, Reaction, Rect, Ribbon,
    StatusBar, StatusBarSegment, TabBar, TabBarEvent, TabItem, Toolbar, ToolbarButton,
    ToolbarEvent, UiEvent, WidgetId,
};

/// [`WidgetId`] the ribbon paints under — what a driver test addresses.
pub const RIBBON_ID: &str = "ribbon-demo:ribbon";

pub struct RibbonDemo {
    ribbon: Ribbon,
    last_message: String,
    ribbon_rect: Cell<Rect>,
}

impl RibbonDemo {
    pub fn new() -> Self {
        let tab_bar = TabBar {
            id: WidgetId::new(RIBBON_ID),
            tabs: vec![
                TabItem {
                    label: "Home".into(),
                    is_active: true,
                    ..Default::default()
                },
                TabItem {
                    label: "Insert".into(),
                    ..Default::default()
                },
                TabItem {
                    label: "View".into(),
                    ..Default::default()
                },
            ],
            show_tab_close: false,
            ..Default::default()
        };
        let toolbars = vec![
            Toolbar::new(WidgetId::new("ribbon-demo:home")).with_buttons(vec![
                Self::action("ribbon-demo:home:new", "New"),
                Self::action("ribbon-demo:home:save", "Save"),
                ToolbarButton::Separator,
                Self::action("ribbon-demo:home:bold", "Bold"),
            ]),
            Toolbar::new(WidgetId::new("ribbon-demo:insert")).with_buttons(vec![
                Self::action("ribbon-demo:insert:image", "Image"),
                Self::action("ribbon-demo:insert:table", "Table"),
                Self::action("ribbon-demo:insert:link", "Link"),
            ]),
            Toolbar::new(WidgetId::new("ribbon-demo:view")).with_buttons(vec![
                Self::action("ribbon-demo:view:zoom_in", "Zoom In"),
                Self::action("ribbon-demo:view:zoom_out", "Zoom Out"),
            ]),
        ];
        Self {
            ribbon: Ribbon::new(WidgetId::new(RIBBON_ID), tab_bar, toolbars),
            last_message: "Ready. Click a tab, then a toolbar button. q=quit".into(),
            ribbon_rect: Cell::new(Rect::default()),
        }
    }

    fn action(id: &str, label: &str) -> ToolbarButton {
        ToolbarButton::Action {
            spec: None,
            id: WidgetId::new(id),
            label: label.into(),
            icon: None,
            key_hint: None,
            enabled: true,
            is_active: false,
            tooltip: String::new(),
        }
    }

    fn ribbon_rect(backend: &dyn Backend) -> Rect {
        let viewport = backend.viewport();
        let lh = backend.line_height();
        Rect::new(0.0, lh, viewport.width, 2.0 * lh)
    }

    fn activate_tab(&mut self, index: usize) {
        for (i, tab) in self.ribbon.tab_bar.tabs.iter_mut().enumerate() {
            tab.is_active = i == index;
        }
        let label = self
            .ribbon
            .tab_bar
            .tabs
            .get(index)
            .map(|t| t.label.as_str())
            .unwrap_or("?");
        self.last_message = format!("Switched to {label}");
    }

    fn dispatch_toolbar_button(&mut self, id: &WidgetId) {
        self.last_message = format!("Ran: {}", id.as_str());
    }
}

impl Default for RibbonDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLogic for RibbonDemo {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let viewport = backend.viewport();
        let lh = backend.line_height();

        let title_rect = Rect::new(0.0, 0.0, viewport.width, lh);
        let _ = backend.draw_dyn(
            title_rect,
            &StatusBar {
                id: WidgetId::new("title"),
                left_segments: vec![StatusBarSegment {
                    text: "  Ribbon demo — TabBar + per-tab Toolbar ".into(),
                    fg: Color::rgb(255, 255, 255),
                    bg: Color::rgb(30, 30, 30),
                    bold: true,
                    action_id: None,
                }],
                right_segments: vec![],
            },
            &(),
        );

        let ribbon_rect = Self::ribbon_rect(backend);
        self.ribbon_rect.set(ribbon_rect);
        let _ = backend.draw_dyn(ribbon_rect, &self.ribbon, &());

        let status_rect = Rect::new(0.0, viewport.height - lh, viewport.width, lh);
        let _ = backend.draw_dyn(
            status_rect,
            &StatusBar {
                id: WidgetId::new("status"),
                left_segments: vec![StatusBarSegment {
                    text: format!("  {} ", self.last_message),
                    fg: Color::rgb(255, 255, 255),
                    bg: Color::rgb(40, 80, 120),
                    bold: false,
                    action_id: None,
                }],
                right_segments: vec![StatusBarSegment {
                    text: " q=quit ".into(),
                    fg: Color::rgb(200, 200, 200),
                    bg: Color::rgb(40, 80, 120),
                    bold: false,
                    action_id: None,
                }],
            },
            &(),
        );
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        let mut tree = FrameTree::new();
        tree.push(
            self.ribbon.id,
            self.ribbon_rect.get(),
            Box::new(self.ribbon.clone()),
        );
        tree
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

            UiEvent::TabBar(_, TabBarEvent::TabActivated { index }) => {
                self.activate_tab(index);
                Reaction::Redraw
            }

            UiEvent::Toolbar(_, ToolbarEvent::ButtonClicked { id, .. }) => {
                self.dispatch_toolbar_button(&id);
                Reaction::Redraw
            }

            UiEvent::WindowResized { .. } => Reaction::Redraw,
            _ => Reaction::Continue,
        }
    }
}
