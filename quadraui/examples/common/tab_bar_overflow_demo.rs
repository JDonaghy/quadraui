//! Minimal `AppLogic` demonstrating a `TabBar` whose tabs overflow the
//! available width: a dozen tabs, more than fit in a typical terminal
//! column count. The TUI layout reserves one column on each side that
//! has hidden tabs and paints a `‹`/`›` chevron into it (see
//! `quadraui::primitives::tab_bar::cell_paint::paint`'s "Scroll arrows"
//! visual contract) instead of silently clipping with no indicator.
//!
//! Left/Right moves which tab is active; the strip scrolls to keep it
//! in view and the chevrons update to match whichever side still has
//! tabs hidden.

use std::cell::Cell;

use quadraui::{
    AppLogic, Backend, Color, FrameTree, NamedKey, Reaction, Rect, ScreenLayout, StatusBar,
    StatusBarSegment, Surface, TabBar, TabBarEvent, TabItem, UiEvent, WidgetId,
};

const TAB_COUNT: usize = 12;

pub struct TabBarOverflowDemo {
    /// Index into this demo's own (fixed) tab list the descriptor marks
    /// active — Left/Right moves it; the bar's own TUI layout resolves
    /// the scroll offset that keeps it visible.
    active: usize,
    /// Strip rect the last `render` painted into — see
    /// [`super::wide_tab_bar_demo::WideTabBarDemo::strip`] for why this
    /// is a `Cell` read back by `frame_tree` rather than re-derived
    /// there.
    strip: Cell<Rect>,
}

impl TabBarOverflowDemo {
    pub fn new() -> Self {
        Self {
            active: 0,
            strip: Cell::new(Rect::new(0.0, 0.0, 0.0, 0.0)),
        }
    }

    fn id() -> WidgetId {
        WidgetId::new("tab-bar-overflow-demo:tabs")
    }

    fn status(&self) -> StatusBar {
        StatusBar {
            id: WidgetId::new("tab-bar-overflow-demo:status"),
            left_segments: vec![StatusBarSegment {
                text: format!(" active: tab {} of {} ", self.active + 1, TAB_COUNT),
                fg: Color::rgb(255, 255, 255),
                bg: Color::rgb(40, 80, 120),
                bold: true,
                action_id: None,
            }],
            right_segments: vec![StatusBarSegment {
                text: " ←/→ moves the active tab · q quit ".to_string(),
                fg: Color::rgb(220, 220, 220),
                bg: Color::rgb(40, 80, 120),
                bold: false,
                action_id: None,
            }],
        }
    }

    fn bar(&self) -> TabBar {
        TabBar {
            id: Self::id(),
            tabs: (0..TAB_COUNT)
                .map(|i| TabItem {
                    label: format!("file{:02}.rs", i + 1),
                    is_active: i == self.active,
                    is_dirty: false,
                    is_preview: false,
                    is_closable: true,
                })
                .collect(),
            scroll_offset: 0,
            right_segments: vec![],
            active_accent: Some(Color::rgb(80, 160, 240)),
            show_tab_close: true,
            compact: false,
            ..Default::default()
        }
    }
}

impl Default for TabBarOverflowDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLogic for TabBarOverflowDemo {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let viewport = backend.viewport();
        let strip = Rect::new(0.0, 0.0, viewport.width, backend.chrome_line_height());
        self.strip.set(strip);
        let mut frame = ScreenLayout::new();
        frame.push(Surface::Widget {
            rect: strip,
            widget: Box::new(self.bar()),
        });
        frame.push(Surface::Widget {
            rect: Rect::new(
                0.0,
                viewport.height - strip.height,
                viewport.width,
                strip.height,
            ),
            widget: Box::new(self.status()),
        });
        let _ = frame.draw(backend);
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        let mut tree = FrameTree::new();
        tree.push(Self::id(), self.strip.get(), Box::new(self.bar()));
        tree
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        match event {
            UiEvent::KeyPressed {
                key: quadraui::Key::Char('q'),
                ..
            } => Reaction::Exit,
            UiEvent::KeyPressed {
                key: quadraui::Key::Named(NamedKey::Right),
                ..
            } => {
                self.active = (self.active + 1).min(TAB_COUNT - 1);
                Reaction::Redraw
            }
            UiEvent::KeyPressed {
                key: quadraui::Key::Named(NamedKey::Left),
                ..
            } => {
                self.active = self.active.saturating_sub(1);
                Reaction::Redraw
            }
            UiEvent::TabBar(_, TabBarEvent::TabActivated { index }) if index < TAB_COUNT => {
                self.active = index;
                Reaction::Redraw
            }
            _ => Reaction::Continue,
        }
    }
}
