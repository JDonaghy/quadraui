//! Backend-agnostic app code for the ShellView example
//! ([`tui_shell`] / [`gtk_shell`]).
//!
//! Demonstrates a VS Code-style app shell with:
//! - 3 sidebar panels (Explorer, Search, Source Control) each backed
//!   by a [`Sidebar`] with real tree rows
//! - 1 bottom activity bar item (Settings)
//! - Toggle/switch/resize behaviour driven by [`ShellView`]
//! - Status bar showing last action
//!
//! Controls:
//! - click activity bar icons   toggle / switch panels
//! - drag divider               resize sidebar
//! - click sidebar rows         select row
//! - `Tab`                       focus activity bar (j/k/Enter/Esc to navigate)
//! - `Shift+Tab`                cycle sidebar sections
//! - `↑` / `↓`                  scroll / select in sidebar
//! - `q` / `Esc`                quit

use quadraui::compose::app_shell::{PanelDefinition, ShellEvent, ShellView, ShellViewState};
use quadraui::DrawsPrimitives;
use quadraui::{
    ActivityBarEvent, AppLogic, Backend, Color, Decoration, Handled, Key, NamedKey, NavigationMode,
    Reaction, Rect, SectionSize, Sidebar, SidebarAction, SidebarSectionDef, SidebarState,
    StatusBar, StatusBarSegment, StyledText, TreeRow, UiEvent, WidgetId,
};

pub struct ShellApp {
    shell: ShellView,
    shell_state: ShellViewState,
    explorer: Panel,
    search: Panel,
    git: Panel,
    last_message: String,
}

impl ShellApp {
    pub fn new() -> Self {
        let panels = vec![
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
            PanelDefinition {
                id: WidgetId::new("panel:git"),
                icon: "G".into(),
                tooltip: "Source Control".into(),
                title: "SOURCE CONTROL".into(),
            },
        ];
        let bottom = vec![PanelDefinition {
            id: WidgetId::new("panel:settings"),
            icon: "*".into(),
            tooltip: "Settings".into(),
            title: "Settings".into(),
        }];

        // All widths are in line_height multiples — portable across
        // TUI (1 lh = 1 cell) and GTK (1 lh ≈ 16px).
        let shell = ShellView::new(panels, 20.0)
            .with_bottom_items(bottom)
            .with_min_width(8.0)
            .with_max_width(50.0)
            .with_activity_bar_width(3.0);

        let explorer = build_explorer_sidebar();
        let search = build_search_sidebar();
        let git = build_git_sidebar();

        Self {
            shell,
            shell_state: ShellViewState::default(),
            explorer,
            search,
            git,
            last_message: "Tab=focus bar | click icons | drag divider | q=quit".into(),
        }
    }

    fn active_sidebar_mut(&mut self) -> Option<&mut Panel> {
        let id = self.shell.active_panel_id()?;
        match id.as_str() {
            "panel:explorer" => Some(&mut self.explorer),
            "panel:search" => Some(&mut self.search),
            "panel:git" => Some(&mut self.git),
            _ => None,
        }
    }

    fn active_sidebar(&self) -> Option<&Panel> {
        let id = self.shell.active_panel_id()?;
        match id.as_str() {
            "panel:explorer" => Some(&self.explorer),
            "panel:search" => Some(&self.search),
            "panel:git" => Some(&self.git),
            _ => None,
        }
    }

    fn status_bar(&self) -> StatusBar {
        let fg = Color::rgb(220, 220, 220);
        let bg = if self.shell.activity_keyboard_focused() {
            Color::rgb(80, 60, 130)
        } else {
            Color::rgb(0, 122, 204)
        };
        let dim_bg = Color::rgb(30, 30, 40);
        let hint = if self.shell.activity_keyboard_focused() {
            " j/k=move  l/Enter=activate  Esc=dismiss ".into()
        } else {
            " Tab=focus bar  q=quit ".into()
        };
        StatusBar {
            id: WidgetId::new("shell-status"),
            left_segments: vec![StatusBarSegment {
                text: format!(" {} ", self.last_message),
                fg,
                bg,
                bold: false,
                action_id: None,
            }],
            right_segments: vec![StatusBarSegment {
                text: hint,
                fg: Color::rgb(180, 180, 180),
                bg: dim_bg,
                bold: false,
                action_id: None,
            }],
        }
    }
}

impl Default for ShellApp {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLogic for ShellApp {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let viewport = backend.viewport();
        let lh = backend.line_height();
        let status_h = lh;
        let shell_area = Rect::new(0.0, 0.0, viewport.width, viewport.height - status_h);
        let status_area = Rect::new(0.0, viewport.height - status_h, viewport.width, status_h);

        let layout = self.shell.render(&self.shell_state, backend, shell_area);

        if let Some(sidebar_bounds) = layout.sidebar_content_bounds {
            if self.shell.sidebar_visible() {
                if let Some(panel) = self.active_sidebar() {
                    let _ = backend.draw_dyn(sidebar_bounds, &panel.sidebar, &());
                }
            }
        }

        // Main content: show a label in the content area.
        let selected_info = self
            .active_sidebar()
            .and_then(|p| {
                let section = p.sidebar.active_section?;
                let path = p.sidebar.tree(section)?.selected_path.as_ref()?;
                Some(format!("section {section}, row {:?}", path))
            })
            .unwrap_or_else(|| "nothing selected".into());
        let main_label = StatusBar {
            id: WidgetId::new("main-label"),
            left_segments: vec![StatusBarSegment {
                text: format!(" Selected: {} ", selected_info),
                fg: Color::rgb(160, 160, 160),
                bg: Color::rgb(30, 30, 30),
                bold: false,
                action_id: None,
            }],
            right_segments: vec![],
        };
        let label_rect = Rect::new(
            layout.main_content_bounds.x,
            layout.main_content_bounds.y,
            layout.main_content_bounds.width,
            lh,
        );
        let _ = backend.draw_dyn(label_rect, &main_label, &());

        let _ = backend.draw_dyn(status_area, &self.status_bar(), &());
    }

    fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
        let viewport = backend.viewport();
        let lh = backend.line_height();
        let status_h = lh;
        let shell_area = Rect::new(0.0, 0.0, viewport.width, viewport.height - status_h);

        match self
            .shell
            .handle_event(&mut self.shell_state, &event, backend, shell_area)
        {
            ShellEvent::PanelChanged { panel_id } => {
                self.last_message = format!("Panel: {}", panel_id.as_str());
                return Reaction::Redraw;
            }
            ShellEvent::SidebarHidden => {
                self.last_message = "Sidebar hidden".into();
                return Reaction::Redraw;
            }
            ShellEvent::SidebarResized { new_width } => {
                self.last_message = format!("Sidebar width: {:.0}", new_width);
                return Reaction::Redraw;
            }
            ShellEvent::BottomPanelResized { new_height } => {
                self.last_message = format!("Bottom panel: {new_height:.0}px");
                return Reaction::Redraw;
            }
            ShellEvent::BottomPanelHidden => {
                self.last_message = "Bottom panel hidden".into();
                return Reaction::Redraw;
            }
            ShellEvent::BottomItemClicked { id } => {
                self.last_message = format!("Settings clicked ({})", id.as_str());
                return Reaction::Redraw;
            }
            ShellEvent::Consumed => return Reaction::Redraw,
            ShellEvent::Ignored => {}
            _ => {}
        }

        // ── Activity-bar keyboard navigation ─────────────────────────────
        // When the bar is focused the backend emits ActivityBar events
        // instead of raw KeyPressed; the consumer maps key strings to the
        // ShellView navigation methods.
        if let UiEvent::ActivityBar(_, ActivityBarEvent::KeyPressed { ref key, .. }) = event {
            match key.as_str() {
                "j" | "Down" => {
                    self.shell.activity_select_next();
                    self.last_message = format!(
                        "Bar cursor → {}",
                        self.shell
                            .activity_selected_id()
                            .map(|id| id.as_str())
                            .unwrap_or("?")
                    );
                    return Reaction::Redraw;
                }
                "k" | "Up" => {
                    self.shell.activity_select_prev();
                    self.last_message = format!(
                        "Bar cursor → {}",
                        self.shell
                            .activity_selected_id()
                            .map(|id| id.as_str())
                            .unwrap_or("?")
                    );
                    return Reaction::Redraw;
                }
                "l" | "Enter" => {
                    if let Some(ev) = self.shell.activity_activate_selected() {
                        self.shell.set_activity_keyboard_focused(false);
                        match ev {
                            ShellEvent::PanelChanged { ref panel_id } => {
                                self.last_message = format!("Panel: {}", panel_id.as_str());
                            }
                            ShellEvent::SidebarHidden => {
                                self.last_message = "Sidebar hidden".into();
                            }
                            ShellEvent::BottomItemClicked { ref id } => {
                                self.last_message = format!("Settings clicked ({})", id.as_str());
                            }
                            _ => {}
                        }
                    }
                    return Reaction::Redraw;
                }
                "Escape" | "h" | "Left" => {
                    self.shell.set_activity_keyboard_focused(false);
                    self.last_message = "Focus returned to editor".into();
                    return Reaction::Redraw;
                }
                // Honour the global quit key even while the bar is focused
                // so users are not stranded (the bar hints do not show q=quit
                // when focused, but muscle memory is hard to break).
                "q" => return Reaction::Exit,
                _ => return Reaction::Continue,
            }
        }

        // ── Tab → focus the activity bar ─────────────────────────────────
        if let UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Tab),
            ..
        } = event
        {
            if !self.shell.activity_keyboard_focused() {
                self.shell.set_activity_keyboard_focused(true);
                self.shell.activity_set_cursor(0);
                self.last_message = format!(
                    "Activity bar focused ({})",
                    self.shell
                        .activity_selected_id()
                        .map(|id| id.as_str())
                        .unwrap_or("?")
                );
                return Reaction::Redraw;
            }
        }

        // Forward events to the active sidebar panel.
        if self.shell.sidebar_visible() {
            let layout = self.shell.shell_layout(shell_area, lh);
            if let Some(sidebar_bounds) = layout.sidebar_content_bounds {
                if let Some(panel) = self.active_sidebar_mut() {
                    let handled = panel.sidebar.handle_event(
                        &mut panel.state,
                        &event,
                        backend,
                        sidebar_bounds,
                    );
                    let mut message = None;
                    if let Handled::Event(actions) = &handled {
                        for action in actions {
                            panel.sidebar.apply(action);
                            match action {
                                SidebarAction::RowSelected { section, path } => {
                                    message =
                                        Some(format!("Selected: section {section}, row {path:?}"));
                                }
                                SidebarAction::HeaderActivated { section } => {
                                    message = Some(format!("Header: section {section}"));
                                }
                                _ => {}
                            }
                        }
                    }
                    if let Some(message) = message {
                        self.last_message = message;
                    }
                    if !matches!(handled, Handled::Ignored) {
                        return Reaction::Redraw;
                    }
                }
            }
        }

        match event {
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
        }
    }
}

// ── Sidebar builders ─────────────────────────────────────────────────

/// A sidebar panel and its gesture state.
struct Panel {
    sidebar: Sidebar,
    state: SidebarState,
}

impl Panel {
    fn new(id: &str, defs: &[SidebarSectionDef]) -> Self {
        Self {
            sidebar: Sidebar::from_defs(WidgetId::new(id), defs),
            state: SidebarState::default(),
        }
    }
}

fn build_explorer_sidebar() -> Panel {
    let mut panel = Panel::new(
        "explorer-sidebar",
        &[
            SidebarSectionDef::new("open-editors", "OPEN EDITORS"),
            SidebarSectionDef::new("project", "PROJECT"),
        ],
    );
    let sidebar = &mut panel.sidebar;
    sidebar.set_rows(
        0,
        vec![
            file_row(&[0], 0, "main.rs"),
            file_row(&[1], 0, "lib.rs"),
            file_row(&[2], 0, "Cargo.toml"),
        ],
    );
    sidebar.set_rows(
        1,
        vec![
            dir_row(&[0], 0, "src/"),
            file_row(&[0, 0], 1, "main.rs"),
            file_row(&[0, 1], 1, "lib.rs"),
            file_row(&[0, 2], 1, "backend.rs"),
            file_row(&[0, 3], 1, "types.rs"),
            dir_row(&[1], 0, "tests/"),
            file_row(&[1, 0], 1, "integration.rs"),
            file_row(&[1, 1], 1, "smoke.rs"),
            dir_row(&[2], 0, "examples/"),
            file_row(&[2, 0], 1, "demo.rs"),
            file_row(&[2, 1], 1, "shell.rs"),
            file_row(&[3], 0, "Cargo.toml"),
            file_row(&[4], 0, "README.md"),
        ],
    );
    sidebar.navigation_mode = NavigationMode::Selection;
    sidebar.active_section = Some(1);
    panel
}

fn build_search_sidebar() -> Panel {
    let mut panel = Panel::new(
        "search-sidebar",
        &[
            SidebarSectionDef {
                id: "results".into(),
                title: "RESULTS".into(),
                show_chevron: false,
                size: SectionSize::EqualShare,
                kind: quadraui::SectionKind::Tree,
            },
            SidebarSectionDef {
                id: "recent".into(),
                title: "RECENT SEARCHES".into(),
                show_chevron: false,
                size: SectionSize::EqualShare,
                kind: quadraui::SectionKind::Tree,
            },
        ],
    );
    let sidebar = &mut panel.sidebar;
    sidebar.set_rows(
        0,
        vec![
            file_row(&[0], 0, "src/main.rs — 3 matches"),
            file_row(&[1], 0, "src/lib.rs — 1 match"),
            file_row(&[2], 0, "tests/smoke.rs — 2 matches"),
        ],
    );
    sidebar.set_rows(
        1,
        vec![
            file_row(&[0], 0, "\"ShellView\""),
            file_row(&[1], 0, "\"draw_activity_bar\""),
            file_row(&[2], 0, "\"Sidebar\""),
        ],
    );
    sidebar.navigation_mode = NavigationMode::Selection;
    sidebar.active_section = Some(0);
    panel
}

fn build_git_sidebar() -> Panel {
    let mut panel = Panel::new(
        "git-sidebar",
        &[
            SidebarSectionDef::new("staged", "STAGED CHANGES"),
            SidebarSectionDef::new("changes", "CHANGES"),
        ],
    );
    let sidebar = &mut panel.sidebar;
    sidebar.set_rows(
        0,
        vec![
            file_row(&[0], 0, "M compose/app_shell.rs"),
            file_row(&[1], 0, "A tui/activity_bar.rs"),
        ],
    );
    sidebar.set_rows(
        1,
        vec![
            file_row(&[0], 0, "M compose/mod.rs"),
            file_row(&[1], 0, "M lib.rs"),
            file_row(&[2], 0, "M tui/backend.rs"),
            file_row(&[3], 0, "M tui/mod.rs"),
            file_row(&[4], 0, "A examples/shell_app.rs"),
        ],
    );
    sidebar.navigation_mode = NavigationMode::Selection;
    sidebar.active_section = Some(1);
    panel
}

fn file_row(path: &[u16], indent: u16, text: &str) -> TreeRow {
    TreeRow {
        path: path.to_vec(),
        indent,
        icon: None,
        text: StyledText::plain(text),
        badge: None,
        is_expanded: None,
        decoration: Decoration::Normal,
        edit: None,
        actions: Vec::new(),
    }
}

fn dir_row(path: &[u16], indent: u16, text: &str) -> TreeRow {
    TreeRow {
        path: path.to_vec(),
        indent,
        icon: None,
        text: StyledText::plain(text),
        badge: None,
        is_expanded: Some(true),
        decoration: Decoration::Header,
        edit: None,
        actions: Vec::new(),
    }
}
