//! Minimal `AppLogic` painting a `TabBar` whose tabs carry `MenuBar`'s own
//! `&`-prefix Alt-activation mnemonic convention, via the new
//! [`TabBar::mnemonics`] field.
//!
//! The point of the demo is **Alt+char activation without a click**: each
//! tab's label (`"&Overview"`, `"&Settings"`) carries an `&` before its
//! mnemonic letter, [`TabBar::mnemonics`] turns on the underline paint for
//! that letter, and pressing `Alt+O` / `Alt+S` activates the matching tab
//! through [`TabBar::find_alt_target`] — resolved the same way
//! [`quadraui::MenuBar::find_alt_target`] resolves a menu's own Alt+key —
//! reached here through the widget's own [`quadraui::Interactive::handle`]
//! via [`drive_ui_event`], never a hand-rolled char scan over the raw key
//! event. A click still activates a tab too, through the same painted
//! [`quadraui::TabBarLayout::hit_test`] every other tab-bar demo uses.
use quadraui::compose::Handled;
use quadraui::primitives::tab_bar::TabBarState;
use quadraui::{
    drive_ui_event, AppLogic, Backend, Color, DrawsPrimitives, Key, Reaction, Rect, StatusBar,
    StatusBarSegment, TabBar, TabBarEvent, TabBarHit, TabItem, UiEvent, WidgetId,
};

/// Mnemonic-bearing tab labels — the `&` marks each tab's Alt-activation
/// letter (`O`, `S`), stripped before painting and underlined in its place.
pub const LABELS: [&str; 2] = ["&Overview", "&Settings"];

pub struct TabMnemonicsDemo {
    active: usize,
    last_action: String,
}

impl TabMnemonicsDemo {
    pub fn new() -> Self {
        Self {
            active: 0,
            last_action: "ready".to_string(),
        }
    }

    fn bar(&self) -> TabBar {
        TabBar {
            id: WidgetId::new("tab-mnemonics-demo:tabs"),
            mnemonics: true,
            tabs: LABELS
                .iter()
                .enumerate()
                .map(|(i, label)| TabItem {
                    label: (*label).to_string(),
                    is_active: i == self.active,
                    is_closable: false,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    /// Bottom hint line — the driver test's window onto which tab last
    /// activated, since the strip's own paint alone can't say whether an
    /// Alt+key or a click triggered it.
    fn hint_bar(&self) -> StatusBar {
        StatusBar {
            id: WidgetId::new("tab-mnemonics-demo:hint"),
            left_segments: vec![StatusBarSegment {
                text: format!(" {} ", self.last_action),
                fg: Color::rgb(255, 255, 255),
                bg: Color::rgb(40, 80, 120),
                bold: true,
                action_id: None,
            }],
            right_segments: vec![StatusBarSegment {
                text: " alt+o / alt+s · q quit ".to_string(),
                fg: Color::rgb(220, 220, 220),
                bg: Color::rgb(40, 80, 120),
                bold: false,
                action_id: None,
            }],
        }
    }
}

impl Default for TabMnemonicsDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLogic for TabMnemonicsDemo {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let viewport = backend.viewport();
        let lh = backend.line_height();
        backend.draw_dyn(Rect::new(0.0, 0.0, viewport.width, lh), &self.bar(), &());
        backend.draw_dyn(
            Rect::new(0.0, viewport.height - lh, viewport.width, lh),
            &self.hint_bar(),
            &(),
        );
    }

    fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
        match event {
            UiEvent::KeyPressed {
                key: Key::Char('q'),
                ..
            } => Reaction::Exit,
            // Every other key (Alt+char included) drives the bar's own
            // `Interactive::handle` — the same seam a click resolves
            // through below, so `TabBar::find_alt_target` is exercised
            // exactly as a real host would reach it.
            UiEvent::KeyPressed { .. } => {
                let viewport = backend.viewport();
                let strip = Rect::new(0.0, 0.0, viewport.width, backend.line_height());
                let mut state = TabBarState::default();
                let handled = drive_ui_event(&self.bar(), &mut state, &event, &*backend, strip)
                    .map(|driven| driven.handled);
                match handled {
                    Some(Handled::Event(TabBarEvent::TabActivated { index })) => {
                        self.active = index;
                        self.last_action = format!(
                            "activated {}",
                            quadraui::primitives::menu_bar::display_text(LABELS[index])
                        );
                        Reaction::Redraw
                    }
                    _ => Reaction::Continue,
                }
            }
            UiEvent::MouseDown { position, .. } => {
                let viewport = backend.viewport();
                let lh = backend.line_height();
                if position.y > lh {
                    return Reaction::Continue;
                }
                let strip =
                    backend.layout_primitive(Rect::new(0.0, 0.0, viewport.width, lh), &self.bar());
                match strip.layout.hit_test(position.x, position.y) {
                    TabBarHit::Tab(i) => {
                        self.active = i;
                        self.last_action = format!(
                            "activated {}",
                            quadraui::primitives::menu_bar::display_text(LABELS[i])
                        );
                        Reaction::Redraw
                    }
                    _ => Reaction::Continue,
                }
            }
            _ => Reaction::Continue,
        }
    }
}
