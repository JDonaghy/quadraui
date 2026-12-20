#![cfg(any(feature = "tui", feature = "gtk"))]
//! Black-box [`ConformanceDriver`] tests for the learner widgets
//! (`compose::{WhichKeyPopup, PendingKeysDisplay, HintLine}`): a pending
//! prefix shows the which-key popup's entries, and `Esc` clears it —
//! driven through the running app's real `handle`/`render` path, not by
//! calling a painter directly.

use quadraui::testing::{ConformanceDriver, LogicalViewport};
use quadraui::DrawsPrimitives;
use quadraui::{
    AppLogic, Backend, HintLine, Key, KeyHint, NamedKey, PendingKeysDisplay, Reaction, Rect,
    UiEvent, WhichKeyPopup, WhichKeyTable,
};

/// An app with a tiny one-prefix "modal keymap": `g` is pending until a
/// motion or `Esc` clears it. Stands in for a real modal-keymap engine
/// (`quadraui-vim`'s `VimEngine`, or a grid app's own cell-motion state
/// machine) — these widgets display whatever such an engine hands them.
struct LearnerAidsApp {
    table: WhichKeyTable,
    which_key: WhichKeyPopup,
    pending: PendingKeysDisplay,
    hint: HintLine,
}

impl LearnerAidsApp {
    fn new() -> Self {
        let mut table = WhichKeyTable::new();
        table.register(
            "g",
            vec![KeyHint::new("gg", "go to first line in the buffer")],
        );

        let mut which_key = WhichKeyPopup::new("whichkey");
        which_key.enabled = true;
        let mut pending = PendingKeysDisplay::new("pending");
        pending.enabled = true;
        let mut hint = HintLine::new("hint");
        hint.enabled = true;
        hint.text = "g = go-to prefix".to_string();

        Self {
            table,
            which_key,
            pending,
            hint,
        }
    }

    fn set_pending(&mut self, prefix: &str) {
        self.pending.pending = prefix.to_string();
        self.which_key.hints = self.table.hints_for(prefix).to_vec();
    }
}

impl AppLogic for LearnerAidsApp {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let viewport = backend.viewport();
        let lh = backend.line_height();

        backend.draw_dyn(Rect::new(0.0, 0.0, viewport.width, lh), &self.hint, &());
        backend.draw_dyn(
            Rect::new(0.0, viewport.height - lh, viewport.width, lh),
            &self.pending,
            &(),
        );
        if self.which_key.visible() {
            let clamp = Rect::new(0.0, lh, viewport.width, viewport.height - 2.0 * lh);
            let rect = self
                .which_key
                .place(2.0, lh, lh, clamp, viewport.width - 4.0, lh * 4.0);
            backend.draw_dyn(rect, &self.which_key, &());
        }
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        match event {
            UiEvent::KeyPressed {
                key: Key::Char('g'),
                ..
            } => {
                self.set_pending("g");
                Reaction::Redraw
            }
            UiEvent::KeyPressed {
                key: Key::Named(NamedKey::Escape),
                ..
            } => {
                self.set_pending("");
                Reaction::Redraw
            }
            _ => Reaction::Continue,
        }
    }
}

const ENTRY: &str = "go to first line in the buffer";

/// Shared body: no popup entry on the first frame, `g` reveals it,
/// `Esc` hides it again.
fn prefix_reveals_entry_escape_hides_it<D: ConformanceDriver<App = LearnerAidsApp>>() {
    let mut driver = D::new_fixture(LearnerAidsApp::new(), LogicalViewport::new(60, 12));
    assert!(
        !driver.screen_has(ENTRY),
        "no prefix pending yet — popup is hidden"
    );

    driver.type_char('g');
    assert!(
        driver.screen_has(ENTRY),
        "`g` pending — the which-key popup shows its registered entry"
    );

    driver.press_named(NamedKey::Escape);
    assert!(
        !driver.screen_has(ENTRY),
        "Esc cleared the pending prefix — the popup is gone again"
    );
}

#[cfg(feature = "tui")]
mod tui {
    use super::*;
    use quadraui::tui::testing::TuiDriver;

    #[test]
    fn prefix_reveals_the_which_key_entry_and_escape_hides_it() {
        prefix_reveals_entry_escape_hides_it::<TuiDriver<LearnerAidsApp>>();
    }
}

#[cfg(feature = "gtk")]
mod gtk {
    use super::*;
    use quadraui::gtk::testing::GtkDriver;

    #[test]
    fn prefix_reveals_the_which_key_entry_and_escape_hides_it() {
        prefix_reveals_entry_escape_hides_it::<GtkDriver<LearnerAidsApp>>();
    }
}
