//! Dropdown combos in a toolbar, Excel Home-tab style — the `AppLogic`
//! `tui_toolbar_combo` and `gtk_toolbar_combo` both run.
//!
//! Three [`ToolbarButton::Combo`]s and a Bold toggle:
//!
//! - Font (`Calibri ▾`): pick from the list.
//! - Size (`11 ▾`): editable — pick from the list or type a size.
//! - Number format (`General ▾`): pick from the list.
//!
//! The bar is routed through the widget contract (`AppLogic::frame_tree`),
//! so a combo's list is its own popup: the runtime paints it above the
//! frame and routes a row press back to the bar. Every `Combo*` event is
//! applied with [`Toolbar::apply_combo_event`], and the status line names
//! the last one.
//!
//! Controls:
//! - click a combo         open (or close) its list
//! - click a list row      choose that value
//! - Up / Down, Enter      move through the open list, choose
//! - type on Size          edit the size; Enter commits it
//! - Esc                   close an open list (quit when none is open)
//! - q                     quit (when not typing into Size)

use std::cell::Cell;

use quadraui::{
    AppLogic, Backend, Color, ComboBox, FrameTree, Key, LayoutCtx, NamedKey, Reaction, Rect,
    ScreenLayout, StatusBar, StatusBarSegment, Surface, Toolbar, ToolbarButton, ToolbarEvent,
    ToolbarItemWidth, UiEvent, WidgetId,
};

/// Fonts the Font combo lists.
pub const FONTS: &[&str] = &["Arial", "Calibri", "Courier New", "Georgia", "Verdana"];
/// Sizes the Size combo lists.
pub const SIZES: &[&str] = &["8", "9", "10", "11", "12", "14", "16", "18", "24"];
/// Formats the Number format combo lists.
pub const FORMATS: &[&str] = &["General", "Number", "Currency", "Percentage", "Date"];

/// The combo demo's state: the bar (combo values included), the last
/// thing it reported, and the rect and character width it last painted
/// at (what `frame_tree` routes against).
pub struct ToolbarComboDemo {
    pub bar: Toolbar,
    pub last_message: String,
    bar_rect: Cell<Rect>,
    char_width: Cell<f32>,
}

fn combo(id: &str, options: &[&str], value: &str, width: f32, editable: bool) -> ToolbarButton {
    let id = WidgetId::new(id);
    let mut combo = ComboBox::new(id, options.iter().map(|o| o.to_string()).collect());
    combo.text = value.into();
    combo.committed = value.into();
    ToolbarButton::Combo {
        id,
        combo,
        width: ToolbarItemWidth::Fixed(width),
        editable,
    }
}

impl ToolbarComboDemo {
    pub fn new() -> Self {
        Self {
            bar: Self::initial_bar(),
            last_message: "click a combo, q = quit".into(),
            bar_rect: Cell::new(Rect::default()),
            char_width: Cell::new(1.0),
        }
    }

    /// Slot widths in cells; a pixel backend scales them by its own
    /// character width so the boxes read the same.
    const FONT_W: f32 = 16.0;
    const SIZE_W: f32 = 7.0;
    const FORMAT_W: f32 = 14.0;

    fn initial_bar() -> Toolbar {
        Toolbar::new(WidgetId::new("demo:home")).with_buttons(vec![
            combo("demo:font", FONTS, "Calibri", Self::FONT_W, false),
            combo("demo:size", SIZES, "11", Self::SIZE_W, true),
            ToolbarButton::Action {
                spec: None,
                id: WidgetId::new("demo:bold"),
                label: "B".into(),
                icon: None,
                key_hint: None,
                enabled: true,
                is_active: false,
                tooltip: "Bold".into(),
            },
            ToolbarButton::Separator,
            combo("demo:format", FORMATS, "General", Self::FORMAT_W, false),
        ])
    }

    /// The committed value of the combo `id` names.
    pub fn value(&self, id: &str) -> String {
        self.combo(id).map(|c| c.committed).unwrap_or_default()
    }

    /// The combo `id` names, as it paints this frame.
    pub fn combo(&self, id: &str) -> Option<ComboBox> {
        self.bar.buttons.iter().find_map(|btn| match btn {
            ToolbarButton::Combo { id: bid, combo, .. } if bid.as_str() == id => {
                Some(combo.clone())
            }
            _ => None,
        })
    }

    fn any_open(&self) -> bool {
        self.bar.buttons.iter().any(|btn| {
            matches!(btn, ToolbarButton::Combo { combo, .. } if combo.open || combo.text != combo.committed)
        })
    }

    /// The bar as it paints at `char_w`: slot widths in that backend's
    /// own character width.
    fn bar_at(&self, char_w: f32) -> Toolbar {
        let mut bar = self.bar.clone();
        for btn in &mut bar.buttons {
            if let ToolbarButton::Combo { width, .. } = btn {
                *width = ToolbarItemWidth::Fixed(width.min_width() * char_w);
            }
        }
        bar
    }

    /// The toolbar's slot, one title line down.
    pub fn toolbar_rect(backend: &dyn Backend) -> Rect {
        let viewport = backend.viewport();
        let lh = backend.line_height();
        let row = LayoutCtx::resolve_row_height(backend.chrome_line_height(), &backend.style());
        Rect::new(0.0, lh, viewport.width, row)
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

impl Default for ToolbarComboDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLogic for ToolbarComboDemo {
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
                    text: "  Toolbar combo demo ".into(),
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
        let char_w = backend.char_width().max(1.0);
        self.char_width.set(char_w);
        frame.push(Surface::Widget {
            rect: bar_rect,
            widget: Box::new(self.bar_at(char_w)),
        });
        frame.push(Surface::Widget {
            rect: Rect::new(0.0, viewport.height - lh, viewport.width, lh),
            widget: Box::new(self.status_bar()),
        });
        frame.draw(backend);
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        // `frame_tree` has no backend to size the bar from, so it routes
        // against the rect and character width `render` last painted at.
        let bar = self.bar_at(self.char_width.get());
        let mut tree = FrameTree::new();
        tree.push(bar.id, self.bar_rect.get(), Box::new(bar));
        tree
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        match event {
            UiEvent::KeyPressed {
                key: Key::Char('q'),
                ..
            } if !self.any_open() => Reaction::Exit,
            UiEvent::KeyPressed {
                key: Key::Named(NamedKey::Escape),
                ..
            } if !self.any_open() => Reaction::Exit,
            UiEvent::Toolbar(_, ToolbarEvent::ButtonClicked { id, .. }) => {
                self.last_message = format!("ran {}", id.as_str());
                Reaction::Redraw
            }
            UiEvent::Toolbar(_, event) => {
                self.last_message = match &event {
                    ToolbarEvent::ComboOpened { id } => format!("opened {}", id.as_str()),
                    ToolbarEvent::ComboChanged { id, value } => {
                        format!("typing {} = {value}", id.as_str())
                    }
                    ToolbarEvent::ComboHighlighted { id, index } => {
                        format!("highlight {} row {index}", id.as_str())
                    }
                    ToolbarEvent::ComboCommitted { id, value } => {
                        format!("{} = {value}", id.as_str())
                    }
                    ToolbarEvent::ComboCancelled { id } => format!("closed {}", id.as_str()),
                    _ => return Reaction::Continue,
                };
                self.bar.apply_combo_event(&event);
                Reaction::Redraw
            }
            UiEvent::WindowResized { .. } => Reaction::Redraw,
            _ => Reaction::Continue,
        }
    }
}
