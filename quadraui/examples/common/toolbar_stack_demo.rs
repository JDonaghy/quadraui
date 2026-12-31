//! Stacked small-button columns in a ribbon `Group` — the `AppLogic`
//! [`tui_toolbar_stack`] and [`gtk_toolbar_stack`] both run.
//!
//! Two captioned [`ToolbarButton::Group`]s, Excel Home-tab style:
//!
//! - "Clipboard": a `ButtonSize::Large` "Paste" beside a
//!   [`ToolbarButton::Stack`] of three small buttons (Cut / Copy /
//!   Painter) whose combined height is the Large button's.
//! - "Font": a two-row Stack of Bold / Italic / Underline / Strike —
//!   two columns of two, filled column-major.
//!
//! Every inner button hit-tests and fires by its own id. Left/Right walk
//! a keyboard focus through every group child in
//! [`quadraui::primitives::toolbar::group_leaves`] order — column-major
//! inside a Stack — painted through `Toolbar::focused_group_child`;
//! Enter fires the focused one. Narrow the window to watch the groups
//! degrade: labels drop first (icon-only), then each group flattens into
//! one row of plain buttons.
//!
//! Controls:
//! - Left / Right   move focus between group children
//! - Enter          fire the focused child
//! - click          fire any button
//! - q / Esc        quit

use quadraui::primitives::button::{ButtonSize, ButtonSpec};
use quadraui::primitives::toolbar::group_leaves;
use quadraui::{
    AppLogic, Backend, Color, DrawsPrimitives, Key, LayoutCtx, NamedKey, Reaction, Rect, StatusBar,
    StatusBarSegment, Toolbar, ToolbarButton, ToolbarHit, UiEvent, WidgetId,
};

pub struct ToolbarStackDemo {
    /// `(top-level group index, group-child index)` of the focused
    /// child, or `None` before the first arrow key.
    focus: Option<(usize, usize)>,
    last_message: String,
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

impl ToolbarStackDemo {
    pub fn new() -> Self {
        Self {
            focus: None,
            last_message: "click or Left/Right + Enter, q = quit".into(),
        }
    }

    /// Reserved height of the toolbar slot, in text rows: the Clipboard
    /// Stack's three rows plus each group's caption row below them —
    /// what `Toolbar::measure` reports for this bar.
    pub const TOOLBAR_ROWS: f32 = 4.0;

    /// The toolbar's slot, one title line down — each of its
    /// [`Self::TOOLBAR_ROWS`] is the row height the toolbar's own layout
    /// counts lines in.
    pub fn toolbar_rect(backend: &dyn Backend) -> Rect {
        let viewport = backend.viewport();
        let lh = backend.line_height();
        let row = LayoutCtx::resolve_row_height(backend.chrome_line_height(), &backend.style());
        Rect::new(0.0, lh, viewport.width, row * Self::TOOLBAR_ROWS)
    }

    /// The bar as it paints this frame.
    pub fn toolbar(&self) -> Toolbar {
        let mut paste_spec = ButtonSpec::new("Paste");
        paste_spec.size = ButtonSize::Large;
        Toolbar::new(WidgetId::new("demo:ribbon"))
            .with_buttons(vec![
                ToolbarButton::Group {
                    id: WidgetId::new("demo:clipboard"),
                    exclusive: false,
                    label: Some("Clipboard".into()),
                    caption: Some("Clipboard".into()),
                    items: vec![
                        ToolbarButton::Action {
                            spec: Some(paste_spec),
                            id: WidgetId::new("demo:paste"),
                            label: "Paste".into(),
                            icon: Some("#".into()),
                            key_hint: None,
                            enabled: true,
                            is_active: false,
                            tooltip: "Paste".into(),
                        },
                        ToolbarButton::Stack {
                            rows: 3,
                            items: vec![
                                action("demo:cut", "Cut", "%"),
                                action("demo:copy", "Copy", "="),
                                action("demo:painter", "Painter", "~"),
                            ],
                        },
                    ],
                },
                ToolbarButton::Group {
                    id: WidgetId::new("demo:font"),
                    exclusive: false,
                    label: Some("Font".into()),
                    caption: Some("Font".into()),
                    items: vec![ToolbarButton::Stack {
                        rows: 2,
                        items: vec![
                            action("demo:bold", "Bold", "*"),
                            action("demo:italic", "Italic", "/"),
                            action("demo:underline", "Underline", "_"),
                            action("demo:strike", "Strike", "^"),
                        ],
                    }],
                },
            ])
            .with_focused_group_child(self.focus)
    }

    /// Every `(group index, child index)` focus can land on, in order:
    /// group by group, each group's children in `group_leaves` order.
    fn focus_stops(bar: &Toolbar) -> Vec<(usize, usize)> {
        bar.buttons
            .iter()
            .enumerate()
            .flat_map(|(gi, btn)| match btn {
                ToolbarButton::Group { items, .. } => (0..group_leaves(items).len())
                    .map(|ci| (gi, ci))
                    .collect::<Vec<_>>(),
                _ => Vec::new(),
            })
            .collect()
    }

    /// The id of the group child `stop` names.
    fn child_id(bar: &Toolbar, (gi, ci): (usize, usize)) -> Option<WidgetId> {
        match bar.buttons.get(gi)? {
            ToolbarButton::Group { items, .. } => match group_leaves(items).get(ci)? {
                ToolbarButton::Action { id, .. } => Some(*id),
                _ => None,
            },
            _ => None,
        }
    }

    fn move_focus(&mut self, forward: bool) {
        let stops = Self::focus_stops(&self.toolbar());
        if stops.is_empty() {
            return;
        }
        let next = match self.focus.and_then(|f| stops.iter().position(|s| *s == f)) {
            None if forward => 0,
            None => stops.len() - 1,
            Some(i) if forward => (i + 1).min(stops.len() - 1),
            Some(i) => i.saturating_sub(1),
        };
        self.focus = Some(stops[next]);
        if let Some(id) = Self::child_id(&self.toolbar(), stops[next]) {
            self.last_message = format!("focus {}", id.as_str());
        }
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

impl Default for ToolbarStackDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLogic for ToolbarStackDemo {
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
                    text: "  Toolbar stack demo ".into(),
                    fg: Color::rgb(255, 255, 255),
                    bg: Color::rgb(30, 30, 30),
                    bold: true,
                    action_id: None,
                }],
                right_segments: vec![],
            },
            &(),
        );

        let rect = Self::toolbar_rect(backend);
        let _ = backend.draw_dyn(rect, &self.toolbar(), &());

        let status_rect = Rect::new(0.0, viewport.height - lh, viewport.width, lh);
        let _ = backend.draw_dyn(status_rect, &self.status_bar(), &());
    }

    fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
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
                key: Key::Named(NamedKey::Right),
                ..
            } => {
                self.move_focus(true);
                Reaction::Redraw
            }
            UiEvent::KeyPressed {
                key: Key::Named(NamedKey::Left),
                ..
            } => {
                self.move_focus(false);
                Reaction::Redraw
            }
            UiEvent::KeyPressed {
                key: Key::Named(NamedKey::Enter),
                ..
            } => {
                let bar = self.toolbar();
                if let Some(id) = self.focus.and_then(|f| Self::child_id(&bar, f)) {
                    self.last_message = format!("fired {}", id.as_str());
                }
                Reaction::Redraw
            }

            UiEvent::MouseDown { position, .. } => {
                let rect = Self::toolbar_rect(backend);
                let bar = self.toolbar();
                let layout = backend.layout_primitive(rect, &bar);
                if let ToolbarHit::Button(id) =
                    layout.hit_test(position.x - rect.x, position.y - rect.y)
                {
                    self.last_message = format!("fired {}", id.as_str());
                    return Reaction::Redraw;
                }
                Reaction::Continue
            }

            UiEvent::WindowResized { .. } => Reaction::Redraw,
            _ => Reaction::Continue,
        }
    }
}
