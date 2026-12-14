//! Backend-agnostic app code for the Rust-native style-classes pilot
//! ([`tui_style_classes`]) — proves the Rust-native "define once, apply
//! everywhere, hover-reactive" styling shape against one primitive
//! (`Button`), without changing `Button` itself.
//!
//! [`StyleClassesDemo`] owns a [`quadraui::StyleSets`] registry and
//! defines a `"primary"` class once: the same tokens the built-in
//! `primary` set already resolves to, plus an explicit `hover` branch
//! (something the built-in has never carried). That class is applied to
//! two buttons ("Save", "Apply") at their [`AppLogic::render`] call site
//! — resolved against the button's own live hover/press/focus signals,
//! then pushed with [`quadraui::with_scoped_style`] around the plain
//! [`quadraui::DrawsPrimitives::draw_dyn`] call every other widget here
//! already uses. A third button ("Cancel") paints with no class at all,
//! for contrast: hovering it still tints (`Button`'s own built-in hover
//! fill, unrelated to this demo), but its bracket colour never changes —
//! only a classed button's does, because only the class's own `hover`
//! branch carries a `border` override.
//!
//! TUI-only (see [`CLAUDE.md`]'s "One backend per issue"); GTK/macOS/Win
//! parity for this pilot is explicitly out of scope here.
//!
//! Controls:
//! - Tab / Shift-Tab    move focus between buttons
//! - Enter / Space       activate the focused button
//! - click a button       focus + activate it
//! - hover "Save"/"Apply" the bracket colour changes (the style class's
//!   own `hover` branch); hovering "Cancel" does not
//! - q / Esc              quit

use std::cell::Cell;

use quadraui::{
    AppLogic, Backend, Button, ButtonVariant, DrawsPrimitives, FrameTree, Key, NamedKey, Reaction,
    Rect, StyleOverride, StyleSets, Theme, UiEvent, WidgetId,
};

const BUTTON_IDS: [&str; 3] = [
    "style-classes:save",
    "style-classes:apply",
    "style-classes:cancel",
];
const LABELS: [&str; 3] = ["Save", "Apply", "Cancel"];
/// Which buttons apply the `"primary"` class — the first two ("apply
/// everywhere": the same class, reused across more than one site); the
/// third stays unclassed, for contrast (see module doc).
const CLASSED: [bool; 3] = [true, true, false];

/// The `"primary"` class this demo defines: the built-in `primary` set's
/// own tokens (`StyleSets::new`'s default), plus an explicit `hover`
/// branch that tints [`StyleOverride::border`] — a token `Button`'s own
/// paint never varies with hover on its own (only the fill does), so a
/// bracket-colour change on hover can only come from this class's own
/// branch, not from `Button`'s built-in tint. That is the property the
/// driver test in `tests/tui_example_driver.rs` pins.
fn primary_class(theme: &Theme) -> StyleOverride {
    let sets = StyleSets::new();
    let base = sets
        .get("primary", theme)
        .expect("StyleSets::new always registers the built-in \"primary\" set");
    StyleOverride {
        hover: Some(Box::new(StyleOverride {
            border: Some(theme.warning_fg),
            ..StyleOverride::default()
        })),
        ..StyleOverride::default()
    }
    .merged_over(base)
}

pub struct StyleClassesDemo {
    sets: StyleSets,
    focused: usize,
    last_message: String,
    /// This frame's button rects, cached at paint time for
    /// [`AppLogic::frame_tree`] and [`AppLogic::extra_tab_stops`] to read
    /// back — `frame_tree`/`extra_tab_stops` are `&self`-only and get no
    /// backend, so the viewport-derived rects computed in `render` (where
    /// the viewport *is* available) are stashed here, the same pattern
    /// `ribbon_demo`'s own `ribbon_rect: Cell<Rect>` already uses.
    button_rects: [Cell<Rect>; 3],
}

impl StyleClassesDemo {
    pub fn new() -> Self {
        let mut sets = StyleSets::new();
        sets.define("primary", primary_class(&Theme::default()));
        Self {
            sets,
            focused: 0,
            last_message: "Tab=move Enter=activate q=quit".into(),
            button_rects: std::array::from_fn(|_| Cell::new(Rect::default())),
        }
    }

    fn body_rect(backend: &dyn Backend) -> Rect {
        let vp = backend.viewport();
        let lh = backend.line_height();
        Rect::new(0.0, 0.0, vp.width, vp.height - lh)
    }

    /// One third of the body width per button, inset by a 1-cell margin
    /// on every side so adjacent buttons never visually touch — same
    /// margin idiom [`crate::grid::GridApp::inset`] uses for its own
    /// tiles.
    fn button_rect(index: usize, body: Rect) -> Rect {
        let n = BUTTON_IDS.len() as f32;
        let cell_w = (body.width / n).floor();
        let margin = 1.0;
        Rect::new(
            body.x + (index as f32) * cell_w + margin,
            body.y + (body.height / 2.0).floor(),
            (cell_w - margin * 2.0).max(1.0),
            1.0,
        )
    }

    fn button(&self, index: usize) -> Button {
        let mut button = Button::new(WidgetId::new(BUTTON_IDS[index]), LABELS[index]);
        button.variant = if CLASSED[index] {
            ButtonVariant::Primary
        } else {
            ButtonVariant::Secondary
        };
        button.focused = index == self.focused;
        button
    }

    fn status_bar(&self) -> quadraui::StatusBar {
        use quadraui::{Color, StatusBarSegment};
        quadraui::StatusBar {
            id: WidgetId::new("style-classes:status"),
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

    fn activate_focused(&mut self) {
        self.last_message = format!("Activated {}", LABELS[self.focused]);
    }
}

impl Default for StyleClassesDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLogic for StyleClassesDemo {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let vp = backend.viewport();
        let lh = backend.line_height();
        let status_rect = Rect::new(0.0, vp.height - lh, vp.width, lh);
        let _ = backend.draw_dyn(status_rect, &self.status_bar(), &());

        let body = Self::body_rect(backend);
        let theme = backend.theme();
        let interaction = quadraui::interaction::ambient_interaction();

        for (index, _) in CLASSED.iter().enumerate().take(BUTTON_IDS.len()) {
            let rect = Self::button_rect(index, body);
            self.button_rects[index].set(rect);
            let button = self.button(index);

            if CLASSED[index] {
                let class = self.sets.resolve(&["primary".to_string()], &theme);
                let is_hovered = interaction.is_hovered(&button.id);
                let is_pressed = interaction.is_pressed(&button.id);
                let resolved = class.resolve(is_hovered, is_pressed, button.focused);
                let _ = quadraui::with_scoped_style(backend, &resolved, |b| {
                    b.draw_dyn(rect, &button, &())
                });
            } else {
                let _ = backend.draw_dyn(rect, &button, &());
            }
        }
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        let mut tree = FrameTree::new();
        for index in 0..BUTTON_IDS.len() {
            let button = self.button(index);
            tree.push(button.id, self.button_rects[index].get(), Box::new(button));
        }
        tree
    }

    fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
        (0..BUTTON_IDS.len())
            .map(|index| (self.button(index).id, self.button_rects[index].get()))
            .collect()
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        match event {
            UiEvent::KeyPressed {
                key: Key::Char('q') | Key::Named(NamedKey::Escape),
                ..
            } => Reaction::Exit,
            UiEvent::FocusChanged(Some(id)) => {
                if let Some(index) = BUTTON_IDS.iter().position(|name| *name == id.as_str()) {
                    self.focused = index;
                }
                Reaction::Redraw
            }
            UiEvent::ButtonActivated { widget } => {
                if let Some(index) = BUTTON_IDS.iter().position(|name| *name == widget.as_str()) {
                    self.focused = index;
                }
                self.activate_focused();
                Reaction::Redraw
            }
            UiEvent::WindowResized { .. } => Reaction::Redraw,
            _ => Reaction::Continue,
        }
    }
}
