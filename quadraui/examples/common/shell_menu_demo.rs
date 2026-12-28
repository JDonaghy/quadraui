//! Backend-agnostic app code for the shell + `AppMenu` regression demo
//! ([`tui_shell_menu`] / [`gtk_shell_menu`]).
//!
//! When an app-level modal visually overlaps `ShellView` chrome (activity bar,
//! sidebar, dividers, bottom-panel grip), it must still receive its `MouseDown`:
//! the chrome must not swallow it via pure position-based hit-testing just
//! because the click's on-screen coordinates land inside a chrome region.
//!
//! The menu bar lives in the shell's title-bar band (`ShellConfig::
//! with_title_bar`) — a plain click on "File" reaches the app normally,
//! since `ShellView::handle_event` doesn't intercept title-bar clicks. But the
//! "File" menu's *dropdown* opens directly below the bar, at the same x
//! as the leftmost bar item — which puts it squarely over the activity
//! bar strip underneath. Clicking a dropdown item whose position falls
//! inside the activity bar's bounds must still activate it, not be consumed
//! as an activity-bar click.
//!
//! The "View" menu's dropdown ("Toggle Sidebar") opens further right,
//! under the "View" bar label — wide enough to reach past the
//! sidebar/main-content divider. A right-click anywhere in the main
//! content area opens a small painted context menu instead, anchored so it
//! also spans the divider. Both exercise the same "an open overlay wins
//! any hit test inside its own rect" rule the shell's divider drag
//! otherwise claims first.
//!
//! Controls:
//! - click "File" (or Alt+F)    opens the dropdown over the activity bar
//! - click "View"                opens a dropdown spanning the divider
//! - right-click main content    opens a context menu spanning the divider
//! - click a dropdown/context item  activates it, even one drawn over
//!   shell chrome
//! - click an activity bar icon  switches panels (when no overlay is open)
//! - q / Esc                     quit (when no overlay is open)

use quadraui::compose::app_shell::{PanelDefinition, ShellEvent, ShellLayout};
use quadraui::DrawsPrimitives;
use quadraui::{
    AppMenu, AppMenuEvent, AppMenuState, Backend, Color, ContextMenu, ContextMenuController,
    ContextMenuItem, ContextMenuOutcome, ContextMenuPlacement, Handled, Key, MenuDef, MouseButton,
    NamedKey, Reaction, Rect, ShellApp as ShellAppTrait, ShellConfig, ShellContext, StatusBar,
    StatusBarSegment, StyledText, UiEvent, WidgetId,
};

pub struct ShellMenuDemo {
    menu: AppMenu,
    menu_state: AppMenuState,
    ctx_menu: ContextMenuController,
    last_action: String,
}

impl ShellMenuDemo {
    pub fn new() -> Self {
        Self {
            menu: AppMenu::new(
                WidgetId::new("menu-bar"),
                vec![
                    MenuDef {
                        id: WidgetId::new("file"),
                        label: "&File".into(),
                        disabled: false,
                        items: vec![
                            action("new", "New File"),
                            action("open", "Open File"),
                            separator(),
                            action("quit", "Quit"),
                        ],
                    },
                    MenuDef {
                        id: WidgetId::new("edit"),
                        label: "&Edit".into(),
                        disabled: false,
                        items: vec![action("undo", "Undo"), action("redo", "Redo")],
                    },
                    MenuDef {
                        id: WidgetId::new("view"),
                        label: "&View".into(),
                        disabled: false,
                        items: vec![action("toggle-sidebar", "Toggle Sidebar")],
                    },
                ],
            ),
            menu_state: AppMenuState::default(),
            ctx_menu: ContextMenuController::new(),
            last_action: "click File, then click an item over the activity bar".into(),
        }
    }

    fn build_context_menu() -> ContextMenu {
        ContextMenu {
            id: WidgetId::new("shell-menu-ctx"),
            items: vec![action("ctx-item", "Context Item Over Divider")],
            selected_idx: 0,
            bg: None,
            placement: ContextMenuPlacement::AnchorPoint,
            glyphs: Default::default(),
        }
    }

    pub fn config() -> ShellConfig {
        ShellConfig::new(
            "Shell Menu Demo",
            vec![
                PanelDefinition {
                    id: WidgetId::new("panel:explorer"),
                    icon: "E".into(),
                    tooltip: "Explorer".into(),
                    title: "EXPLORER".into(),
                },
                PanelDefinition {
                    id: WidgetId::new("panel:search"),
                    icon: "S".into(),
                    tooltip: "Search".into(),
                    title: "SEARCH".into(),
                },
            ],
        )
        // A title-bar band to host the menu bar. `ShellView::handle_event` doesn't
        // intercept title-bar clicks, so opening the menu always reaches
        // the app — it's the dropdown *below* it, anchored at the same x
        // as the "File" bar item, that overlaps the activity bar strip
        // (still 3 line-heights wide, `ShellConfig`'s default) beneath it.
        .with_title_bar(1.0)
    }
}

impl Default for ShellMenuDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl ShellAppTrait for ShellMenuDemo {
    fn render_content(&self, backend: &mut dyn Backend, layout: &ShellLayout) {
        if let Some(bar_rect) = layout.title_bar_bounds {
            self.menu.render(backend, bar_rect);
        }

        let lh = backend.line_height();
        let status = StatusBar {
            id: WidgetId::new("shell-menu-status"),
            left_segments: vec![StatusBarSegment {
                text: format!(" {} ", self.last_action),
                fg: Color::rgb(200, 200, 200),
                bg: Color::rgb(30, 30, 30),
                bold: false,
                action_id: None,
            }],
            right_segments: vec![],
        };
        let status_rect = Rect::new(
            layout.main_content_bounds.x,
            layout.main_content_bounds.y,
            layout.main_content_bounds.width,
            lh.min(layout.main_content_bounds.height),
        );
        let _ = backend.draw_dyn(status_rect, &status, &());

        // Painted above everything else, per `ContextMenuController`'s
        // contract — a no-op when nothing is open.
        self.ctx_menu.render(backend);
    }

    fn handle(
        &mut self,
        event: UiEvent,
        backend: &mut dyn Backend,
        ctx: &ShellContext,
    ) -> Reaction {
        // Route through the context-menu controller first — an open
        // menu's own press/dismiss handling takes priority over both the
        // app menu below and the shell chrome's own position-based hit
        // test.
        match self.ctx_menu.handle(&event, backend) {
            ContextMenuOutcome::Event(UiEvent::ContextMenuItemActivated(id)) => {
                self.last_action = format!("activated: {}", id.as_str());
                return Reaction::Redraw;
            }
            ContextMenuOutcome::Event(_) => return Reaction::Redraw,
            ContextMenuOutcome::Consumed => return Reaction::Redraw,
            ContextMenuOutcome::Ignored => {}
        }
        if let UiEvent::MouseDown {
            button: MouseButton::Right,
            position,
            ..
        } = &event
        {
            self.ctx_menu
                .open(Self::build_context_menu(), *position, backend);
            return Reaction::Redraw;
        }

        let Some(bar_rect) = ctx.title_bar_bounds() else {
            return Reaction::Continue;
        };

        match self
            .menu
            .handle_ui_event(&mut self.menu_state, &event, backend, bar_rect)
        {
            Handled::Event(AppMenuEvent::Activated(id)) => {
                self.last_action = format!("activated: {}", id.as_str());
                if id.as_str() == "quit" {
                    return Reaction::Exit;
                }
                Reaction::Redraw
            }
            Handled::Ignored => match event {
                UiEvent::KeyPressed {
                    key: Key::Char('q'),
                    ..
                }
                | UiEvent::KeyPressed {
                    key: Key::Named(NamedKey::Escape),
                    ..
                } => Reaction::Exit,
                UiEvent::WindowResized { .. } => Reaction::Redraw,
                _ => Reaction::Continue,
            },
            _ => Reaction::Redraw,
        }
    }

    fn on_shell_event_ctx(&mut self, event: &ShellEvent, _ctx: &ShellContext) {
        match event {
            ShellEvent::PanelChanged { panel_id } => {
                self.last_action = format!("Panel: {}", panel_id.as_str());
            }
            ShellEvent::SidebarHidden => {
                self.last_action = "Sidebar hidden".into();
            }
            ShellEvent::SidebarResized { .. } => {
                self.last_action = "Sidebar resized".into();
            }
            _ => {}
        }
    }
}

fn action(id: &str, label: &str) -> ContextMenuItem {
    ContextMenuItem {
        id: Some(WidgetId::new(id)),
        label: StyledText::plain(label),
        ..Default::default()
    }
}

fn separator() -> ContextMenuItem {
    ContextMenuItem::default()
}
