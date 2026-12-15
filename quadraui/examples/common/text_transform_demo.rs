//! Backend-agnostic app code for the `text_transform` style token
//! ([`tui_text_transform`]) — confirms [`quadraui::StyleOverride::text_transform`]
//! reaches a real paint call the same way every other `style_override_tokens!`
//! token does: a resolved [`quadraui::StyleOverride`] pushed with
//! [`quadraui::with_scoped_style`] around a plain
//! [`quadraui::DrawsPrimitives::draw_dyn`] call, the same bracket
//! [`style_classes_demo`]/[`switch_style_demo`] already use for their own
//! tokens.
//!
//! Three `Button`s share the identical lower-case label ("save"): the
//! first paints with no override at all, the second with
//! [`quadraui::TextTransform::Uppercase`], the third with
//! [`quadraui::TextTransform::Capitalize`] — so the only visible
//! difference between them is this one token, not a different label
//! string. Unlike [`style_classes_demo`]/[`switch_style_demo`], this
//! token has no hover branch to pin (it is a plain, state-independent
//! string transform — see [`quadraui::TextTransform`]'s own doc), so
//! this demo applies each override once per button rather than
//! resolving against live hover/press/focus signals.
//!
//! TUI-only (see `CLAUDE.md`'s "One backend per issue"); GTK/macOS/Win
//! parity is explicitly out of scope here — `Button`'s own
//! `native_surface_paint::paint` applies [`quadraui::Style::text_transform`]
//! from the identical `Style` this demo pushes, so no further per-backend
//! work is needed to extend it there.
//!
//! Controls:
//! - Tab / Shift-Tab    move focus between buttons
//! - Enter / Space      activate the focused button
//! - click a button     focus + activate it
//! - q / Esc            quit

use std::cell::Cell;

use quadraui::{
    AppLogic, Backend, Button, DrawsPrimitives, FrameTree, Key, NamedKey, Reaction, Rect,
    StyleOverride, TextTransform, UiEvent, WidgetId,
};

const BUTTON_IDS: [&str; 3] = [
    "text-transform:plain",
    "text-transform:upper",
    "text-transform:capitalize",
];
/// Identical lower-case label on every button — the only thing that
/// varies between them is each one's own `text_transform` override, not
/// the label string.
const LABEL: &str = "save";
/// Each button's own override — `None` for the first (plain, no push at
/// all), matching [`quadraui::Style::text_transform`]'s own "no override
/// behaves exactly like before this field existed" default.
const TRANSFORMS: [Option<TextTransform>; 3] = [
    None,
    Some(TextTransform::Uppercase),
    Some(TextTransform::Capitalize),
];

pub struct TextTransformDemo {
    focused: usize,
    last_message: String,
    /// This frame's button rects, cached at paint time for
    /// [`AppLogic::frame_tree`]/[`AppLogic::extra_tab_stops`] to read back
    /// — the same `Cell<Rect>` stash [`style_classes_demo::StyleClassesDemo`]
    /// already uses, since `frame_tree`/`extra_tab_stops` are `&self`-only
    /// and get no backend.
    button_rects: [Cell<Rect>; 3],
}

impl TextTransformDemo {
    pub fn new() -> Self {
        Self {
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
    /// margin idiom [`style_classes_demo::StyleClassesDemo::button_rect`]
    /// uses for its own buttons.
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
        let mut button = Button::new(WidgetId::new(BUTTON_IDS[index]), LABEL);
        button.focused = index == self.focused;
        button
    }

    fn status_bar(&self) -> quadraui::StatusBar {
        use quadraui::{Color, StatusBarSegment};
        quadraui::StatusBar {
            id: WidgetId::new("text-transform:status"),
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
        self.last_message = format!("Activated button {}", self.focused + 1);
    }
}

impl Default for TextTransformDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLogic for TextTransformDemo {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let vp = backend.viewport();
        let lh = backend.line_height();
        let status_rect = Rect::new(0.0, vp.height - lh, vp.width, lh);
        let _ = backend.draw_dyn(status_rect, &self.status_bar(), &());

        let body = Self::body_rect(backend);

        for (index, transform) in TRANSFORMS.iter().enumerate().take(BUTTON_IDS.len()) {
            let rect = Self::button_rect(index, body);
            self.button_rects[index].set(rect);
            let button = self.button(index);

            match transform {
                None => {
                    let _ = backend.draw_dyn(rect, &button, &());
                }
                Some(text_transform) => {
                    let over = StyleOverride::new().text_transform(*text_transform);
                    let _ = quadraui::with_scoped_style(backend, &over, |b| {
                        b.draw_dyn(rect, &button, &())
                    });
                }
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
