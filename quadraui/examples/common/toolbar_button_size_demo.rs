//! `ButtonSize`/`ButtonSpec::size` `AppLogic` ([`tui_toolbar_button_size`]).
//!
//! A two-row [`Toolbar`] with one plain `Action` ("Open", side-by-side
//! icon + label), one top-level `Action` whose `spec.size` toggles
//! between [`ButtonSize::Normal`] and [`ButtonSize::Large`], and a
//! `ToolbarButton::Group` holding a permanently-`Large` "Bold" child
//! beside a plain "Italic" one — the icon-above-label stacked layout
//! `cell_paint` resolves for a `Large` item, top-level or inside a
//! `Group`, whenever the toolbar area actually has a second row to
//! stack into (see `ButtonSize`'s own doc).
//!
//! Controls:
//! - l          toggle the "New" button between `Normal` and `Large`
//! - click      fire any button's action
//! - q / Esc    quit

use quadraui::primitives::button::{ButtonSize, ButtonSpec};
use quadraui::{
    AppLogic, Backend, Color, DrawsPrimitives, Key, NamedKey, Reaction, Rect, StatusBar,
    StatusBarSegment, Toolbar, ToolbarButton, ToolbarHit, UiEvent, WidgetId,
};

pub struct ToolbarButtonSizeDemo {
    /// `ButtonSize` the "New" action currently paints at — `l` flips it.
    large: bool,
    last_message: String,
}

impl ToolbarButtonSizeDemo {
    pub fn new() -> Self {
        Self {
            large: true,
            last_message: "l = toggle size, click a button, q = quit".into(),
        }
    }

    /// Reserved height of the toolbar slot, in rows — 2 rows so the
    /// `Large` size actually has a second row to stack its label into
    /// (see `ButtonSize::Large`'s own doc for the 1-row fallback this
    /// demo deliberately avoids by always reserving 2).
    const TOOLBAR_ROWS: f32 = 2.0;

    fn toolbar_rect(backend: &dyn Backend) -> Rect {
        let viewport = backend.viewport();
        let lh = backend.line_height();
        Rect::new(0.0, lh, viewport.width, lh * Self::TOOLBAR_ROWS)
    }

    fn toolbar(&self) -> Toolbar {
        let mut new_spec = ButtonSpec::new("New");
        new_spec.size = if self.large {
            ButtonSize::Large
        } else {
            ButtonSize::Normal
        };
        let mut bold_spec = ButtonSpec::new("Bold");
        bold_spec.size = ButtonSize::Large;
        Toolbar::new(WidgetId::new("demo:toolbar")).with_buttons(vec![
            ToolbarButton::Action {
                spec: Some(new_spec),
                id: WidgetId::new("demo:new"),
                label: "New".into(),
                icon: Some("+".into()),
                key_hint: None,
                enabled: true,
                is_active: false,
                tooltip: "Create a new document".into(),
            },
            ToolbarButton::Action {
                spec: None,
                id: WidgetId::new("demo:open"),
                label: "Open".into(),
                icon: Some("o".into()),
                key_hint: None,
                enabled: true,
                is_active: false,
                tooltip: "Open an existing document".into(),
            },
            // A `Group` whose `Large` child ("Bold") stacks icon over
            // label into its own two `content_rows`, the same shape the
            // top-level "New" button gets when `self.large` — proof the
            // stacked layout isn't a top-level-only special case.
            ToolbarButton::Group {
                id: WidgetId::new("demo:format"),
                exclusive: false,
                label: None,
                caption: None,
                items: vec![
                    ToolbarButton::Action {
                        spec: Some(bold_spec),
                        id: WidgetId::new("demo:bold"),
                        label: "Bold".into(),
                        icon: Some("B".into()),
                        key_hint: None,
                        enabled: true,
                        is_active: false,
                        tooltip: "Toggle bold".into(),
                    },
                    ToolbarButton::Action {
                        spec: None,
                        id: WidgetId::new("demo:italic"),
                        label: "Italic".into(),
                        icon: Some("I".into()),
                        key_hint: None,
                        enabled: true,
                        is_active: false,
                        tooltip: "Toggle italic".into(),
                    },
                ],
            },
        ])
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
            right_segments: vec![StatusBarSegment {
                text: format!(
                    " size:{}  l=toggle  q=quit ",
                    if self.large { "Large" } else { "Normal" }
                ),
                fg: Color::rgb(200, 200, 200),
                bg: Color::rgb(40, 80, 120),
                bold: false,
                action_id: None,
            }],
        }
    }

    fn dispatch(&mut self, id: &WidgetId) {
        match id.as_str() {
            "demo:new" => self.last_message = "New".into(),
            "demo:open" => self.last_message = "Open".into(),
            "demo:bold" => self.last_message = "Bold".into(),
            "demo:italic" => self.last_message = "Italic".into(),
            other => self.last_message = format!("Unknown action: {other}"),
        }
    }
}

impl Default for ToolbarButtonSizeDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLogic for ToolbarButtonSizeDemo {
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
                    text: "  Toolbar button-size demo ".into(),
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
                key: Key::Char('l'),
                ..
            } => {
                self.large = !self.large;
                Reaction::Redraw
            }

            UiEvent::MouseDown { position, .. } => {
                let rect = Self::toolbar_rect(backend);
                let bar = self.toolbar();
                let layout = backend.layout_primitive(rect, &bar);
                if let ToolbarHit::Button(id) =
                    layout.hit_test(position.x - rect.x, position.y - rect.y)
                {
                    self.dispatch(&id);
                    return Reaction::Redraw;
                }
                Reaction::Continue
            }

            UiEvent::WindowResized { .. } => Reaction::Redraw,
            _ => Reaction::Continue,
        }
    }
}
