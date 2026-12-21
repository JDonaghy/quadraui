//! Backend-agnostic app code for the learner-widgets demo
//! ([`tui_learner_aids`] / [`gtk_learner_aids`]).
//!
//! Demonstrates the three learner widgets from `quadraui::compose`:
//!
//! - **[`quadraui::HintLine`]** — a permanent one-line reminder of the
//!   keys this tiny "modal keymap" understands.
//! - **[`quadraui::PendingKeysDisplay`]** — the chord typed so far
//!   (`"g"`) while a prefix is pending.
//! - **[`quadraui::WhichKeyPopup`]** — the floating list of valid next
//!   keys after that prefix, built from the app's own
//!   [`quadraui::WhichKeyTable`]. Typing the second key of a registered
//!   pair (`g` then `g`, or `g` then `_`) "runs" it (shown in the hint
//!   line); any other key, or `Esc`, just clears the pending prefix.
//!
//! None of the three widgets decided any of that — this app's own
//! `pending`/`sync_pending` is the "modal keymap engine" every real
//! host (`quadraui-vim`'s `VimEngine`, or a grid app's own cell-motion
//! state machine) would supply instead.
//!
//! Controls:
//! - `g` — start the `g` prefix (shows the pending-keys strip and, after
//!   it, the which-key popup)
//! - `g` then `g` — run "go to first line"
//! - `g` then `_` — run "go to last non-blank"
//! - `Esc` — clear a pending prefix
//! - `q` — quit

use quadraui::DrawsPrimitives;
use quadraui::{
    AppLogic, Backend, Color, HintLine, Key, KeyHint, NamedKey, PendingKeysDisplay, Reaction, Rect,
    StatusBar, StatusBarSegment, UiEvent, WhichKeyPopup, WhichKeyTable, WidgetId,
};

pub struct LearnerAidsDemo {
    table: WhichKeyTable,
    which_key: WhichKeyPopup,
    pending_display: PendingKeysDisplay,
    hint_line: HintLine,
    pending: String,
    last_message: String,
}

impl LearnerAidsDemo {
    pub fn new() -> Self {
        let mut table = WhichKeyTable::new();
        table.register(
            "g",
            vec![
                KeyHint::new("gg", "go to first line"),
                KeyHint::new("g_", "go to last non-blank"),
            ],
        );

        let mut which_key = WhichKeyPopup::new("learner:whichkey");
        which_key.enabled = true;
        let mut pending_display = PendingKeysDisplay::new("learner:pending");
        pending_display.enabled = true;
        let mut hint_line = HintLine::new("learner:hint");
        hint_line.enabled = true;
        hint_line.text = "g = go-to prefix (gg/g_)  |  Esc = clear  |  q = quit".to_string();

        let mut app = Self {
            table,
            which_key,
            pending_display,
            hint_line,
            pending: String::new(),
            last_message: String::new(),
        };
        app.sync_pending();
        app
    }

    /// Push [`Self::pending`] onto the pending-keys strip and resolve its
    /// which-key hints from [`Self::table`] — the one place that keeps
    /// all three widgets agreeing with the app's own pending-prefix
    /// state.
    fn sync_pending(&mut self) {
        self.pending_display.pending = self.pending.clone();
        self.which_key.hints = self.table.hints_for(&self.pending).to_vec();
    }

    fn start_prefix(&mut self, prefix: char) {
        self.pending = prefix.to_string();
        self.last_message.clear();
        self.sync_pending();
    }

    fn clear_prefix(&mut self) {
        self.pending.clear();
        self.sync_pending();
    }
}

impl Default for LearnerAidsDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLogic for LearnerAidsDemo {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let viewport = backend.viewport();
        let lh = backend.line_height();
        let cw = backend.char_width();

        // The permanent hint line, top row.
        let hint_rect = Rect::new(0.0, 0.0, viewport.width, lh);
        backend.draw_dyn(hint_rect, &self.hint_line, &());

        // A status line under it: the last completed command, if any.
        let message = if self.last_message.is_empty() {
            " (type g, then gg or g_) ".to_string()
        } else {
            format!(" {} ", self.last_message)
        };
        let status = StatusBar {
            id: WidgetId::new("learner:status"),
            left_segments: vec![StatusBarSegment {
                text: message,
                fg: Color::rgb(220, 220, 220),
                bg: Color::rgb(37, 37, 38),
                bold: false,
                action_id: None,
            }],
            right_segments: Vec::new(),
        };
        backend.draw_dyn(Rect::new(0.0, lh, viewport.width, lh), &status, &());

        // The pending-keys ("showcmd") strip, bottom-left row.
        let pending_rect = Rect::new(0.0, viewport.height - lh, viewport.width, lh);
        backend.draw_dyn(pending_rect, &self.pending_display, &());

        // The which-key popup, anchored just under the pending strip,
        // once a prefix is actually pending.
        if self.which_key.visible() {
            let anchor_x = cw * 2.0;
            let anchor_y = lh * 2.0;
            let clamp = Rect::new(0.0, lh * 2.0, viewport.width, viewport.height - lh * 3.0);
            // Wide enough for the longest "key  description" row plus
            // borders and padding, so no description is dropped.
            let widest = self
                .which_key
                .hints
                .iter()
                .map(|h| h.key.chars().count() + h.description.chars().count())
                .max()
                .unwrap_or(0);
            let width = cw * (widest as f32 + 6.0);
            let rect = self
                .which_key
                .place(anchor_x, anchor_y, lh, clamp, width, lh * 6.0);
            backend.draw_dyn(rect, &self.which_key, &());
        }
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        match event {
            UiEvent::KeyPressed {
                key: Key::Char('q'),
                ..
            } => Reaction::Exit,
            UiEvent::KeyPressed {
                key: Key::Named(NamedKey::Escape),
                ..
            } => {
                if self.pending.is_empty() {
                    Reaction::Exit
                } else {
                    self.clear_prefix();
                    Reaction::Redraw
                }
            }
            UiEvent::KeyPressed {
                key: Key::Char('g'),
                ..
            } if self.pending.is_empty() => {
                self.start_prefix('g');
                Reaction::Redraw
            }
            UiEvent::KeyPressed {
                key: Key::Char(c), ..
            } if self.pending == "g" => {
                let chord: String = ['g', c].iter().collect();
                self.last_message = match self.table.hints_for("g").iter().find(|h| h.key == chord)
                {
                    Some(hint) => format!("Ran {chord}: {}", hint.description),
                    None => format!("{chord} isn't a registered motion"),
                };
                self.clear_prefix();
                Reaction::Redraw
            }
            UiEvent::WindowResized { .. } => Reaction::Redraw,
            _ => Reaction::Continue,
        }
    }
}
