//! Backend-agnostic app code for the Rust-native style-classes pilot's
//! second primitive ([`tui_switch_style`]) — confirms the
//! [`style_classes_demo`] shape generalizes beyond `Button` rather than
//! being accidentally `Button`-specific, and dogfoods
//! [`quadraui::StyleOverride`]'s builder setters (as an alternative to a
//! struct literal with `..StyleOverride::default()`) for defining the
//! class.
//!
//! [`SwitchStyleDemo`] owns a [`quadraui::StyleSets`] registry and
//! defines an `"accent-switch"` class once, built with
//! [`quadraui::StyleOverride::new`]'s builder rather than a struct
//! literal: a `hover` branch that tints [`quadraui::StyleOverride::border`].
//! `Switch`'s own cell-grid painter (`src/primitives/switch.rs`'s
//! `cell_paint::paint`) never varies the track's bracket colour with
//! hover on its own — only `focused` and `disabled` move it — so a
//! bracket-colour change on hover can only come from this class's own
//! `hover` branch. That class is applied to two switches
//! ("Notifications", "Auto-save") at their [`AppLogic::render`] call
//! site, resolved against the switch's own live hover/press/focus
//! signals, then pushed with [`quadraui::with_scoped_style`] around the
//! plain [`quadraui::DrawsPrimitives::draw_dyn`] call every other widget
//! here already uses. A third switch ("Telemetry") paints with no class
//! at all, for contrast: hovering it never moves its bracket colour.
//!
//! TUI-only (see `CLAUDE.md`'s "One backend per issue"); GTK/macOS/Win
//! parity for this pilot is explicitly out of scope here.
//!
//! Controls:
//! - Tab / Shift-Tab      move focus between switches
//! - Enter / Space        toggle the focused switch
//! - click a switch       focus + toggle it
//! - hover "Notifications"/"Auto-save"  the bracket colour changes (the
//!                         style class's own `hover` branch); hovering
//!                         "Telemetry" does not
//! - q / Esc              quit

use std::cell::Cell;

use quadraui::{
    AppLogic, Backend, DrawsPrimitives, FrameTree, Key, NamedKey, Reaction, Rect, StyleOverride,
    StyleSets, Switch, Theme, UiEvent, WidgetId,
};

const SWITCH_IDS: [&str; 3] = [
    "switch-style:notifications",
    "switch-style:autosave",
    "switch-style:telemetry",
];
const LABELS: [&str; 3] = ["Notifications", "Auto-save", "Telemetry"];
/// Which switches apply the `"accent-switch"` class — the first two
/// ("apply everywhere": the same class, reused across more than one
/// site); the third stays unclassed, for contrast (see module doc).
const CLASSED: [bool; 3] = [true, true, false];
/// Cell width of a `Switch`'s own `[● ]` track (`TUI_SWITCH_WIDTH` in
/// `src/primitives/switch.rs`), plus a 1-cell margin on each side.
const SWITCH_WIDTH: f32 = 4.0;

/// The `"accent-switch"` class this demo defines, built with
/// [`StyleOverride::new`]'s builder rather than a struct literal — the
/// ergonomic surface this pilot adds. Its only token is a `hover` branch
/// overriding [`StyleOverride::border`], which resolves onto
/// [`Theme::border_fg`] — the exact field `Switch`'s own cell painter
/// reads for its bracket colour when the switch is enabled and
/// unfocused. That is the property the driver test in
/// `tests/tui_example_driver.rs` pins.
fn accent_switch_class(theme: &Theme) -> StyleOverride {
    StyleOverride::new().hover(|h| h.border(theme.warning_fg))
}

pub struct SwitchStyleDemo {
    sets: StyleSets,
    switches: [Switch; 3],
    focused: usize,
    last_message: String,
    /// This frame's switch rects, cached at paint time for
    /// [`AppLogic::frame_tree`] and [`AppLogic::extra_tab_stops`] to read
    /// back — same `Cell<Rect>` stash [`style_classes_demo::StyleClassesDemo`]
    /// already uses, since `frame_tree`/`extra_tab_stops` are `&self`-only
    /// and get no backend.
    switch_rects: [Cell<Rect>; 3],
}

impl SwitchStyleDemo {
    pub fn new() -> Self {
        let mut sets = StyleSets::new();
        sets.define("accent-switch", accent_switch_class(&Theme::default()));
        let switches = std::array::from_fn(|index| Switch::new(WidgetId::new(SWITCH_IDS[index])));
        Self {
            sets,
            switches,
            focused: 0,
            last_message: "Tab=move Enter=toggle q=quit".into(),
            switch_rects: std::array::from_fn(|_| Cell::new(Rect::default())),
        }
    }

    pub(crate) fn body_rect(backend: &dyn Backend) -> Rect {
        let vp = backend.viewport();
        let lh = backend.line_height();
        Rect::new(0.0, 0.0, vp.width, vp.height - lh)
    }

    /// One third of the body width per switch, inset by a 1-cell margin
    /// on the left so adjacent switches never visually touch — same
    /// margin idiom [`style_classes_demo::StyleClassesDemo::button_rect`]
    /// uses for its own buttons. `pub(crate)` (unlike that sibling
    /// helper) so the driver test can find each switch's own bracket
    /// cell without re-deriving this arithmetic or hardcoding
    /// coordinates of its own.
    pub(crate) fn switch_rect(index: usize, body: Rect) -> Rect {
        let n = SWITCH_IDS.len() as f32;
        let cell_w = (body.width / n).floor();
        let margin = 1.0;
        Rect::new(
            body.x + (index as f32) * cell_w + margin,
            body.y + (body.height / 2.0).floor(),
            SWITCH_WIDTH,
            1.0,
        )
    }

    fn switch(&self, index: usize) -> Switch {
        let mut switch = self.switches[index].clone();
        switch.focused = index == self.focused;
        switch
    }

    fn status_bar(&self) -> quadraui::StatusBar {
        use quadraui::{Color, StatusBarSegment};
        quadraui::StatusBar {
            id: WidgetId::new("switch-style:status"),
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
        }
    }
}

impl Default for SwitchStyleDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLogic for SwitchStyleDemo {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let vp = backend.viewport();
        let lh = backend.line_height();
        let status_rect = Rect::new(0.0, vp.height - lh, vp.width, lh);
        let _ = backend.draw_dyn(status_rect, &self.status_bar(), &());

        let body = Self::body_rect(backend);
        let theme = backend.theme();
        let interaction = quadraui::interaction::ambient_interaction();

        for index in 0..SWITCH_IDS.len() {
            let rect = Self::switch_rect(index, body);
            self.switch_rects[index].set(rect);
            let switch = self.switch(index);

            if CLASSED[index] {
                let class = self.sets.resolve(&["accent-switch".to_string()], &theme);
                let is_hovered = interaction.is_hovered(&switch.id);
                let is_pressed = interaction.is_pressed(&switch.id);
                let resolved = class.resolve(is_hovered, is_pressed, switch.focused);
                let _ = quadraui::with_scoped_style(backend, &resolved, |b| {
                    b.draw_dyn(rect, &switch, &())
                });
            } else {
                let _ = backend.draw_dyn(rect, &switch, &());
            }
        }
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        let mut tree = FrameTree::new();
        for index in 0..SWITCH_IDS.len() {
            let switch = self.switch(index);
            tree.push(switch.id, self.switch_rects[index].get(), Box::new(switch));
        }
        tree
    }

    fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
        (0..SWITCH_IDS.len())
            .map(|index| (self.switch(index).id, self.switch_rects[index].get()))
            .collect()
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        match event {
            UiEvent::KeyPressed {
                key: Key::Char('q') | Key::Named(NamedKey::Escape),
                ..
            } => Reaction::Exit,
            UiEvent::FocusChanged(Some(id)) => {
                if let Some(index) = SWITCH_IDS.iter().position(|name| *name == id.as_str()) {
                    self.focused = index;
                }
                Reaction::Redraw
            }
            UiEvent::SwitchToggled { widget, value } => {
                if let Some(index) = SWITCH_IDS.iter().position(|name| *name == widget.as_str()) {
                    self.focused = index;
                    self.switches[index].value = value;
                    self.last_message =
                        format!("{} {}", LABELS[index], if value { "on" } else { "off" });
                }
                Reaction::Redraw
            }
            UiEvent::WindowResized { .. } => Reaction::Redraw,
            _ => Reaction::Continue,
        }
    }
}
