//! Minimal `AppLogic` demonstrating `TabBar`'s drag-to-reorder gesture:
//! press a tab, drag it past another, release, and
//! [`quadraui::TabBarEvent::TabReordered`] moves it in this demo's own
//! `tabs: Vec<String>` — the same `Vec::remove` + `Vec::insert` shift any
//! app applies to its own tab list.
//!
//! Routed entirely through the widget contract, the same shape
//! [`super::wide_tab_bar_demo::WideTabBarDemo`] uses: the bar paints as a
//! [`quadraui::Surface::Widget`] and is handed to
//! [`quadraui::AppLogic::frame_tree`], so the runtime's own pointer
//! capture (armed by [`quadraui::TabBar`]'s `Down` handler) keeps
//! delivering `Move`/`Up` to the bar even once the drag crosses outside
//! its own strip.

use std::cell::Cell;

use quadraui::{
    AppLogic, Backend, Color, FrameTree, Reaction, Rect, ScreenLayout, StatusBar, StatusBarSegment,
    Surface, TabBar, TabBarEvent, TabItem, UiEvent, WidgetId,
};

pub struct TabBarReorderDemo {
    /// This demo's own tab order — the "app-owned model" a `TabReordered`
    /// event mutates, the same way an app's real tab list would.
    tabs: Vec<String>,
    /// Index into `tabs` the descriptor marks active.
    active: usize,
    /// The last `TabReordered { from_index, to_index }` this demo saw,
    /// for the status line's readout. `None` until the first drag.
    last_reorder: Option<(usize, usize)>,
    /// Strip rect the last `render` painted into — see
    /// [`super::wide_tab_bar_demo::WideTabBarDemo::strip`] for why this is
    /// a `Cell` read back by `frame_tree` rather than re-derived there.
    strip: Cell<Rect>,
}

impl TabBarReorderDemo {
    pub fn new() -> Self {
        Self {
            tabs: vec!["one.rs", "two.rs", "three.rs", "four.rs"]
                .into_iter()
                .map(str::to_string)
                .collect(),
            active: 0,
            last_reorder: None,
            strip: Cell::new(Rect::new(0.0, 0.0, 0.0, 0.0)),
        }
    }

    fn id() -> WidgetId {
        WidgetId::new("tab-bar-reorder-demo:tabs")
    }

    /// The reorder readout plus the current tab order, so a driven test
    /// can confirm the move happened without hardcoding screen
    /// coordinates — `find()`/`screen_contains()` read it as plain text.
    fn status(&self) -> StatusBar {
        let reorder_text = match self.last_reorder {
            Some((from, to)) => format!(" last reorder: {from} -> {to} "),
            None => " last reorder: none ".to_string(),
        };
        StatusBar {
            id: WidgetId::new("tab-bar-reorder-demo:status"),
            left_segments: vec![
                StatusBarSegment {
                    text: reorder_text,
                    fg: Color::rgb(255, 255, 255),
                    bg: Color::rgb(40, 80, 120),
                    bold: true,
                    action_id: None,
                },
                StatusBarSegment {
                    text: format!(" order: {} ", self.tabs.join(", ")),
                    fg: Color::rgb(220, 220, 220),
                    bg: Color::rgb(40, 80, 120),
                    bold: false,
                    action_id: None,
                },
            ],
            right_segments: vec![StatusBarSegment {
                text: " drag a tab · q quit ".to_string(),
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
            tabs: self
                .tabs
                .iter()
                .enumerate()
                .map(|(i, label)| TabItem {
                    label: label.clone(),
                    is_active: i == self.active,
                    is_dirty: false,
                    is_preview: false,
                    is_closable: false,
                })
                .collect(),
            scroll_offset: 0,
            right_segments: vec![],
            active_accent: Some(Color::rgb(80, 160, 240)),
            show_tab_close: false,
            compact: false,
            ..Default::default()
        }
    }

    /// Move `tabs[from]` to index `to`, the same `Vec::remove` +
    /// `Vec::insert` shift [`TabBarEvent::TabReordered`]'s own doc
    /// describes, and keep `active` pointed at the same logical tab.
    fn reorder(&mut self, from: usize, to: usize) {
        if from == to || from >= self.tabs.len() {
            return;
        }
        let moved = self.tabs.remove(from);
        self.tabs.insert(to.min(self.tabs.len()), moved);
        self.active = if self.active == from {
            to
        } else if from < to && self.active > from && self.active <= to {
            self.active - 1
        } else if to < from && self.active >= to && self.active < from {
            self.active + 1
        } else {
            self.active
        };
        self.last_reorder = Some((from, to));
    }
}

impl Default for TabBarReorderDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLogic for TabBarReorderDemo {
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
            UiEvent::TabBar(_, TabBarEvent::TabActivated { index }) if index < self.tabs.len() => {
                self.active = index;
                Reaction::Redraw
            }
            UiEvent::TabBar(
                _,
                TabBarEvent::TabReordered {
                    from_index,
                    to_index,
                },
            ) => {
                self.reorder(from_index, to_index);
                Reaction::Redraw
            }
            _ => Reaction::Continue,
        }
    }
}
