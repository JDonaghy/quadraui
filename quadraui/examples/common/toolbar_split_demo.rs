//! Split buttons in a ribbon toolbar — the `AppLogic` `tui_toolbar_split`
//! and `gtk_toolbar_split` both run.
//!
//! Two captioned [`ToolbarButton::Group`]s, Excel Home-tab style:
//!
//! - "Clipboard": a `ButtonSize::Large` split "Paste" (icon over
//!   `Paste ▾`) beside a two-row Stack of Cut / Copy.
//! - "Editing": a split "Sum", a split "Sort", and a plain pull-down
//!   "Find" ([`ToolbarButton::MenuButton`]) inside the same group.
//!
//! The bar is routed through the widget contract (`AppLogic::frame_tree`),
//! so a click on a split's body arrives as `ToolbarEvent::ButtonClicked`
//! and a click on its `▾` as `ToolbarEvent::MenuRequested`; the status
//! line names which. Hovering either half tints the whole split.
//!
//! Controls:
//! - click body     run the button's action
//! - click `▾`      request the button's menu
//! - Tab, then Enter on the focused split runs it; Alt+Down opens its menu
//! - q / Esc        quit

use std::cell::Cell;

use quadraui::primitives::button::{ButtonSize, ButtonSpec};
use quadraui::{
    AppLogic, Backend, Color, ContextMenuItem, FrameTree, Key, LayoutCtx, NamedKey, Reaction, Rect,
    ScreenLayout, StatusBar, StatusBarSegment, StyledText, Surface, Toolbar, ToolbarButton,
    ToolbarEvent, UiEvent, WidgetId,
};

/// The split/menu-button ribbon demo's state: the last thing the bar
/// reported, and the rect it last painted at (what `frame_tree` routes
/// against).
pub struct ToolbarSplitDemo {
    pub last_message: String,
    bar_rect: Cell<Rect>,
}

fn menu(items: &[&str]) -> Vec<ContextMenuItem> {
    items
        .iter()
        .map(|label| ContextMenuItem {
            id: Some(WidgetId::new(format!("menu:{label}"))),
            label: StyledText::plain(label.to_string()),
            ..Default::default()
        })
        .collect()
}

fn split(id: &str, label: &str, icon: &str, items: &[&str]) -> ToolbarButton {
    ToolbarButton::SplitButton {
        id: WidgetId::new(id),
        label: label.into(),
        icon: Some(icon.into()),
        menu: menu(items),
        enabled: true,
        is_active: false,
        tooltip: format!("{label} (▾ for more)"),
        spec: None,
    }
}

fn action(id: &str, label: &str, icon: &str) -> ToolbarButton {
    ToolbarButton::Action {
        spec: None,
        id: WidgetId::new(id),
        label: label.into(),
        icon: Some(icon.into()),
        key_hint: None,
        enabled: true,
        is_active: false,
        tooltip: String::new(),
    }
}

impl ToolbarSplitDemo {
    pub fn new() -> Self {
        Self {
            last_message: "click a body or a ▾, q = quit".into(),
            bar_rect: Cell::new(Rect::default()),
        }
    }

    /// Reserved height of the toolbar slot, in text rows: the Large
    /// Paste's icon and label rows plus each group's caption row.
    pub const TOOLBAR_ROWS: f32 = 3.0;

    /// The toolbar's slot, one title line down.
    pub fn toolbar_rect(backend: &dyn Backend) -> Rect {
        let viewport = backend.viewport();
        let lh = backend.line_height();
        let row = LayoutCtx::resolve_row_height(backend.chrome_line_height(), &backend.style());
        Rect::new(0.0, lh, viewport.width, row * Self::TOOLBAR_ROWS)
    }

    /// The bar as it paints this frame.
    pub fn toolbar(&self) -> Toolbar {
        let mut paste = split("demo:paste", "Paste", "#", &["Paste", "Paste Values"]);
        if let ToolbarButton::SplitButton { spec, .. } = &mut paste {
            let mut large = ButtonSpec::new("Paste");
            large.size = ButtonSize::Large;
            *spec = Some(large);
        }
        Toolbar::new(WidgetId::new("demo:ribbon")).with_buttons(vec![
            ToolbarButton::Group {
                id: WidgetId::new("demo:clipboard"),
                exclusive: false,
                label: Some("Clipboard".into()),
                caption: Some("Clipboard".into()),
                items: vec![
                    paste,
                    ToolbarButton::Stack {
                        rows: 2,
                        items: vec![
                            action("demo:cut", "Cut", "%"),
                            action("demo:copy", "Copy", "="),
                        ],
                    },
                ],
            },
            ToolbarButton::Group {
                id: WidgetId::new("demo:editing"),
                exclusive: false,
                label: Some("Editing".into()),
                caption: Some("Editing".into()),
                items: vec![
                    split("demo:sum", "Sum", "S", &["Sum", "Average", "Count"]),
                    split("demo:sort", "Sort", "^", &["Sort A-Z", "Sort Z-A"]),
                    ToolbarButton::MenuButton {
                        id: WidgetId::new("demo:find"),
                        label: "Find".into(),
                        icon: None,
                        menu: menu(&["Find", "Replace", "Go To"]),
                    },
                ],
            },
        ])
    }

    /// How many entries the pull-down `id` names carries.
    fn menu_len(&self, id: &WidgetId) -> usize {
        fn find(buttons: &[ToolbarButton], id: &WidgetId) -> Option<usize> {
            buttons.iter().find_map(|btn| match btn {
                ToolbarButton::SplitButton { id: bid, menu, .. }
                | ToolbarButton::MenuButton { id: bid, menu, .. }
                    if bid == id =>
                {
                    Some(menu.len())
                }
                ToolbarButton::Group { items, .. } | ToolbarButton::Stack { items, .. } => {
                    find(items, id)
                }
                _ => None,
            })
        }
        find(&self.toolbar().buttons, id).unwrap_or(0)
    }

    fn status_bar(&self) -> StatusBar {
        StatusBar {
            id: WidgetId::new("status"),
            left_segments: vec![StatusBarSegment {
                text: format!("  {} ", self.last_message),
                fg: Color::rgb(255, 255, 255),
                bg: Color::rgb(40, 80, 120),
                bold: false,
                action_id: None,
            }],
            right_segments: vec![],
        }
    }
}

impl Default for ToolbarSplitDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLogic for ToolbarSplitDemo {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let viewport = backend.viewport();
        let lh = backend.line_height();
        let mut frame = ScreenLayout::new();
        frame.push(Surface::Widget {
            rect: Rect::new(0.0, 0.0, viewport.width, lh),
            widget: Box::new(StatusBar {
                id: WidgetId::new("title"),
                left_segments: vec![StatusBarSegment {
                    text: "  Split button demo ".into(),
                    fg: Color::rgb(255, 255, 255),
                    bg: Color::rgb(30, 30, 30),
                    bold: true,
                    action_id: None,
                }],
                right_segments: vec![],
            }),
        });
        let bar_rect = Self::toolbar_rect(backend);
        self.bar_rect.set(bar_rect);
        frame.push(Surface::Widget {
            rect: bar_rect,
            widget: Box::new(self.toolbar()),
        });
        frame.push(Surface::Widget {
            rect: Rect::new(0.0, viewport.height - lh, viewport.width, lh),
            widget: Box::new(self.status_bar()),
        });
        frame.draw(backend);
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        // `frame_tree` has no backend to size the bar from, so it routes
        // against the rect `render` last painted it at.
        let bar = self.toolbar();
        let mut tree = FrameTree::new();
        tree.push(bar.id, self.bar_rect.get(), Box::new(bar));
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
            UiEvent::Toolbar(_, ToolbarEvent::ButtonClicked { id, .. }) => {
                self.last_message = format!("ran {}", id.as_str());
                Reaction::Redraw
            }
            UiEvent::Toolbar(_, ToolbarEvent::MenuRequested { id, .. }) => {
                self.last_message =
                    format!("menu for {} ({} items)", id.as_str(), self.menu_len(&id));
                Reaction::Redraw
            }
            UiEvent::WindowResized { .. } => Reaction::Redraw,
            _ => Reaction::Continue,
        }
    }
}
