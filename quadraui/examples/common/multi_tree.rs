//! Backend-agnostic Debug-sidebar consumer pattern using
//! [`Sidebar`] — the composite widget that handles MSV + TreeView
//! interaction (scroll, selection, keyboard nav, scrollbar drag).
//!
//! The app defines 4 sections, sets row data, drives the widget with
//! [`Sidebar::handle_event`] and applies each [`SidebarAction`] it
//! answers. All interaction logic (Tab cycling, arrow scrolling, click
//! dispatch, scrollbar drag) is the widget's own.
//!
//! Controls:
//! - mouse click on header        activate that section
//! - mouse click on body row      activate + select
//! - mouse click on scrollbar     drag thumb / page via track
//! - `Tab` / `Shift+Tab`          cycle active section
//! - `↑` / `↓`                    scroll active section
//! - `Enter`                      select first row of active section
//! - `q` / `Esc`                  quit

use quadraui::DrawsPrimitives;
use quadraui::{
    AppLogic, Backend, Color, Decoration, Handled, Key, NamedKey, NavigationMode, Reaction, Rect,
    ScrollMode, Sidebar, SidebarAction, SidebarSectionDef, SidebarState, StatusBar,
    StatusBarInteraction, StatusBarSegment, StyledText, TreeRow, UiEvent, WidgetId,
};

const STATUS_BAR_LINES: f32 = 1.5;

pub struct DebugSidebar {
    sidebar: Sidebar,
    sidebar_state: SidebarState,
    status_interaction: StatusBarInteraction,
    last_action: String,
}

impl DebugSidebar {
    pub fn new() -> Self {
        let mut sidebar = Sidebar::from_defs(
            WidgetId::new("debug-sidebar"),
            &[
                SidebarSectionDef::new("variables", "VARIABLES"),
                SidebarSectionDef::new("watch", "WATCH"),
                SidebarSectionDef::new("call-stack", "CALL STACK"),
                SidebarSectionDef::new("breakpoints", "BREAKPOINTS"),
            ],
        );
        sidebar.set_rows(0, fake_rows("v", 12));
        sidebar.set_rows(1, fake_rows("w", 8));
        sidebar.set_rows(2, fake_rows("frame", 5));
        sidebar.set_rows(3, fake_rows("bp", 0));
        sidebar.navigation_mode = NavigationMode::Selection;
        sidebar.scroll_mode = ScrollMode::WholePanel;
        sidebar.active_section = Some(0);
        Self {
            sidebar,
            sidebar_state: SidebarState::default(),
            status_interaction: StatusBarInteraction::new(),
            last_action: "—".into(),
        }
    }

    fn sidebar_rect(backend: &dyn Backend) -> Rect {
        let viewport = backend.viewport();
        let status_h = backend.line_height() * STATUS_BAR_LINES;
        Rect::new(
            0.0,
            0.0,
            viewport.width,
            (viewport.height - status_h).max(0.0),
        )
    }

    fn status_rect(backend: &dyn Backend) -> Rect {
        let viewport = backend.viewport();
        let status_h = backend.line_height() * STATUS_BAR_LINES;
        Rect::new(
            0.0,
            (viewport.height - status_h).max(0.0),
            viewport.width,
            status_h,
        )
    }

    fn build_status_bar(&self) -> StatusBar {
        let active = match self.sidebar.active_section {
            Some(i) => format!("section {i}"),
            None => "<none>".into(),
        };
        let fg = Color::rgb(220, 220, 220);
        let bg = Color::rgb(40, 40, 60);
        let btn_bg = Color::rgb(60, 60, 90);
        StatusBar {
            id: WidgetId::new("multi-tree-status"),
            left_segments: vec![
                StatusBarSegment {
                    text: format!(" active: {active}  last: {} ", self.last_action),
                    fg,
                    bg,
                    bold: false,
                    action_id: None,
                },
                StatusBarSegment {
                    text: " ▶ Run ".into(),
                    fg,
                    bg: btn_bg,
                    bold: true,
                    action_id: Some(WidgetId::new("run")),
                },
                StatusBarSegment {
                    text: " ■ Stop ".into(),
                    fg,
                    bg: btn_bg,
                    bold: true,
                    action_id: Some(WidgetId::new("stop")),
                },
            ],
            right_segments: vec![StatusBarSegment {
                text: " mouse / Tab / ↑↓ / Enter / r=edit / q ".into(),
                fg,
                bg,
                bold: false,
                action_id: None,
            }],
        }
    }
}

impl Default for DebugSidebar {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLogic for DebugSidebar {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let sidebar = Self::sidebar_rect(backend);
        let status = Self::status_rect(backend);
        let _ = backend.draw_dyn(sidebar, &self.sidebar, &());
        // `StatusBarInteraction` owns the press/release state machine;
        // it resolves clicks against the same layout the widget contract
        // paints with.
        let bar = self.build_status_bar();
        let _ = backend.draw_dyn(status, &bar, &());
        self.status_interaction
            .set_layout(backend.layout_primitive(status, &bar).layout);
    }

    fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
        let status_rect = Self::status_rect(backend);
        match self.status_interaction.handle_event(&event, status_rect) {
            Handled::Event(id) => {
                self.last_action = format!("btn:{}", id.as_str());
                return Reaction::Redraw;
            }
            Handled::Consumed => return Reaction::Redraw,
            Handled::Ignored => {}
        }

        let rect = Self::sidebar_rect(backend);
        match self
            .sidebar
            .handle_event(&mut self.sidebar_state, &event, backend, rect)
        {
            Handled::Event(actions) => {
                for action in actions {
                    self.on_action(&action);
                    self.sidebar.apply(&action);
                }
                Reaction::Redraw
            }
            Handled::Consumed => Reaction::Redraw,
            Handled::Ignored => match event {
                UiEvent::KeyPressed {
                    key: Key::Char('r'),
                    ..
                } => {
                    if let Some(section) = self.sidebar.active_section {
                        let selected = self
                            .sidebar
                            .tree(section)
                            .and_then(|t| t.selected_path.clone());
                        if let Some(path) = selected {
                            let label = format!("item{}", path.last().unwrap_or(&0));
                            let len = label.len();
                            self.sidebar
                                .start_editing(section, path, label, len, Some(0), None);
                        }
                    }
                    Reaction::Redraw
                }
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
        }
    }
}

impl DebugSidebar {
    /// Record what `action` means in the status bar.
    fn on_action(&mut self, action: &SidebarAction) {
        self.last_action = match action {
            SidebarAction::HeaderActivated { section } => format!("header→{section}"),
            SidebarAction::RowSelected { section, path } => format!("sel→{section} {path:?}"),
            SidebarAction::RowActivated { section, path } => {
                format!("dblclick→{section} {path:?}")
            }
            SidebarAction::RowToggleExpand { section, path } => {
                format!("toggle→{section} {path:?}")
            }
            SidebarAction::ContextMenuRequested {
                section,
                path,
                position,
            } => format!(
                "ctx→{section} {path:?} @({:.0},{:.0})",
                position.x, position.y
            ),
            SidebarAction::EditConfirmed { section, path, .. } => {
                format!("edit-ok→{section} {path:?}")
            }
            SidebarAction::EditCancelled { section, path } => {
                format!("edit-cancel→{section} {path:?}")
            }
            _ => return,
        };
    }
}

fn fake_rows(prefix: &str, n: usize) -> Vec<TreeRow> {
    (0..n)
        .map(|i| TreeRow {
            path: vec![i as u16],
            indent: 0,
            icon: None,
            text: StyledText::plain(format!("{prefix}{i}")),
            badge: None,
            is_expanded: None,
            decoration: Decoration::Normal,
            edit: None,
            actions: Vec::new(),
        })
        .collect()
}
