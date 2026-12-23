#![cfg(feature = "tui")]
//! Black-box `TuiDriver` test for the IME composition seam on
//! [`TextInput`]: `UiEvent::Composition*` routed through the generic
//! widget-contract engine (`quadraui::runtime::preprocess_event`'s focus
//! routing, same as `KeyPressed`) into `TextInput::handle`, painted as an
//! inline underlined preedit, and the caret rect recorded in the frame's
//! painted record (`quadraui::primitive::PaintedWidgets`).
//!
//! TUI never emits `Composition*` natively (a terminal delivers
//! already-composed bytes, with no OS-level input-method framework
//! underneath) — every scenario here drives the sequence through
//! `TuiDriver::compose`/`compose_commit`/`compose_cancel`, the
//! `docs/IME_INPUT_PROPOSAL.md` §9 driver-injectable preedit path.

use quadraui::primitive::painted_caret_rect;
use quadraui::tui::testing::TuiDriver;
use quadraui::{
    AppLogic, Backend, FormEvent, FrameTree, Reaction, Rect, ScreenLayout, Surface, TextInput,
    TextInputMeasure, UiEvent, WidgetId,
};

const COLS: u16 = 30;
const ROWS: u16 = 6;
/// A bordered box with room for three content rows.
const AREA: Rect = Rect::new(2.0, 1.0, 20.0, 5.0);

fn input_id() -> WidgetId {
    WidgetId::new("input:ime")
}

/// One `TextInput` routed through the generic `Interactive`/`FrameTree`
/// engine, plus a log of what the app saw — same shape as
/// `tui_widgets_b/widget_contract_text_input.rs`'s own `InputApp`.
struct InputApp {
    input: TextInput,
    changes: Vec<String>,
}

impl InputApp {
    fn new(lines: Vec<&str>) -> Self {
        let mut input = TextInput::new(input_id()).with_has_focus(true);
        input.lines = lines.into_iter().map(String::from).collect();
        Self {
            input,
            changes: Vec::new(),
        }
    }
}

impl AppLogic for InputApp {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let mut frame = ScreenLayout::new();
        frame.push(Surface::Widget {
            rect: AREA,
            widget: Box::new(self.input.clone()),
        });
        frame.draw(backend);
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        let mut tree = FrameTree::new();
        tree.push(input_id(), AREA, Box::new(self.input.clone()));
        tree
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        if let UiEvent::Form(_, FormEvent::TextInputChanged { value, .. }) = event {
            self.changes.push(value.clone());
            // The app owns the buffer; it also parks its own caret at the
            // end of the last line it applied — the same resync
            // convention `widget_contract_text_input.rs`'s `InputApp`
            // uses, which is what keeps the descriptor's own caret in
            // sync with the one `TextInput`'s interaction state walked to.
            self.input.lines = value.split('\n').map(String::from).collect();
            let last = self.input.lines.len().saturating_sub(1);
            self.input.cursor_line = last;
            self.input.cursor_col = self.input.lines[last].chars().count();
        }
        Reaction::Redraw
    }
}

/// Click the second character column of the first content row, which
/// both focuses the widget and parks the caret after that row's first
/// character — see `widget_contract_text_input.rs`'s own `click_first_row`
/// for the column-boundary math.
fn click_first_row(driver: &mut TuiDriver<InputApp>) {
    driver.click(AREA.x + 3.0, AREA.y + 1.0);
}

#[test]
fn composing_paints_the_preedit_inline_without_changing_the_buffer() {
    let mut driver = TuiDriver::new(InputApp::new(vec!["hi"]), COLS, ROWS);
    click_first_row(&mut driver); // caret after "h", before "i"

    driver.compose("n", 0);

    assert!(driver.screen_contains("hni"), "{}", driver.screen());
    assert!(
        driver.app().changes.is_empty(),
        "a preedit must not report a buffer change: {:?}",
        driver.app().changes
    );
}

#[test]
fn composition_commit_inserts_the_committed_text() {
    let mut driver = TuiDriver::new(InputApp::new(vec!["hi"]), COLS, ROWS);
    click_first_row(&mut driver);

    driver.compose("n", 0);
    driver.compose_commit("n");

    assert_eq!(driver.app().changes, vec!["hni".to_string()]);
    assert!(driver.screen_contains("hni"), "{}", driver.screen());
}

#[test]
fn composition_cancel_leaves_the_text_unchanged() {
    let mut driver = TuiDriver::new(InputApp::new(vec!["hi"]), COLS, ROWS);
    click_first_row(&mut driver);

    driver.compose("n", 0);
    driver.compose_cancel();

    assert!(
        driver.app().changes.is_empty(),
        "a cancelled composition must not report a buffer change: {:?}",
        driver.app().changes
    );
    assert!(driver.screen_contains("hi"), "{}", driver.screen());
    assert!(!driver.screen_contains("hni"), "{}", driver.screen());
}

#[test]
fn composition_reports_the_right_uievents_in_sequence() {
    let mut driver = TuiDriver::new(InputApp::new(vec![""]), COLS, ROWS);
    click_first_row(&mut driver);

    // `compose` itself dispatches `CompositionStarted` then
    // `CompositionUpdated`; neither is claimed as a `TextInputChanged`.
    let reaction = driver.compose("n", 0);
    assert_eq!(reaction, Reaction::Redraw, "a preedit still repaints");
    assert!(driver.app().changes.is_empty());

    driver.compose_commit("n");
    assert_eq!(driver.app().changes, vec!["n".to_string()]);
}

/// After an ordinary keystroke (no composition in progress), the
/// descriptor's own caret — which the app resynced from
/// `TextInputChanged` — predicts the same rect the frame actually
/// painted, read back from [`quadraui::primitive::PaintedWidgets`].
#[test]
fn painted_caret_rect_matches_the_painted_caret() {
    let mut driver = TuiDriver::new(InputApp::new(vec![""]), COLS, ROWS);
    click_first_row(&mut driver);
    driver.type_char('h');
    driver.type_char('i');

    let expected = driver
        .app()
        .input
        .layout(AREA, TextInputMeasure::new(1.0, 1.0))
        .cursor_bounds;
    assert!(
        expected.is_some(),
        "the caret must be in the visible window"
    );

    let id = input_id();
    assert_eq!(
        painted_caret_rect(&id),
        Some(expected),
        "the painted record's caret rect must match the layout the \
         descriptor's own (resynced) caret predicts"
    );
}

/// A click alone never fires `TextInputChanged`, so the descriptor's own
/// `cursor_col` stays at its construction-time default (`0`) even after
/// the click has walked the interaction state's caret to column 1. The
/// painted record must follow the interaction state, not the stale
/// descriptor — this is the gap `painted_caret_rect_matches_the_painted_caret`
/// (above) cannot see, because typing afterwards resyncs the descriptor
/// before the record is read.
#[test]
fn painted_caret_rect_matches_a_click_before_any_resync() {
    let mut driver = TuiDriver::new(InputApp::new(vec!["hi"]), COLS, ROWS);
    click_first_row(&mut driver); // caret after "h", before "i" — col 1

    // The descriptor really is still stale: nothing has resynced it.
    assert_eq!(driver.app().input.cursor_col, 0);

    // Mirror what the painter's own relayout resolves against: the
    // descriptor with the caret at the position the click walked the
    // interaction state to, not the descriptor's own fields.
    let mut walked = driver.app().input.clone();
    walked.cursor_line = 0;
    walked.cursor_col = 1;
    let expected = walked
        .layout(AREA, TextInputMeasure::new(1.0, 1.0))
        .cursor_bounds;
    assert!(
        expected.is_some(),
        "the caret must be in the visible window"
    );

    let id = input_id();
    assert_eq!(
        painted_caret_rect(&id),
        Some(expected),
        "the painted record's caret rect must match where the click \
         walked the interaction state's caret to, not the descriptor's \
         stale position"
    );
}

/// Mid-composition, the painted caret sits inside the spliced preedit —
/// the record must match that, not the pre-composition position.
#[test]
fn painted_caret_rect_matches_the_caret_inside_an_in_progress_preedit() {
    let mut driver = TuiDriver::new(InputApp::new(vec!["hi"]), COLS, ROWS);
    click_first_row(&mut driver); // caret after "h", before "i"

    driver.compose("n", 1); // preedit "n", IME cursor after it

    // Mirror the painter's own splice: "n" inserted at col 1 of "hi",
    // caret parked right after it.
    let mut walked = driver.app().input.clone();
    walked.lines = vec!["hni".to_string()];
    walked.cursor_line = 0;
    walked.cursor_col = 2;
    let expected = walked
        .layout(AREA, TextInputMeasure::new(1.0, 1.0))
        .cursor_bounds;
    assert!(
        expected.is_some(),
        "the caret must be in the visible window"
    );

    let id = input_id();
    assert_eq!(
        painted_caret_rect(&id),
        Some(expected),
        "the painted record's caret rect must match the caret painted \
         inside the in-progress preedit"
    );
}

/// A widget with no focus reports no caret rect at all — `Some(None)`,
/// not a stale one left over from a previous frame.
#[test]
fn an_unfocused_input_reports_no_caret_rect() {
    let mut app = InputApp::new(vec!["hi"]);
    app.input.has_focus = false;
    let _driver = TuiDriver::new(app, COLS, ROWS);

    let id = input_id();
    assert_eq!(painted_caret_rect(&id), Some(None));
}
