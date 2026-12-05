#![cfg(feature = "tui")]
//! Black-box coverage for a `Content`-sized `Text` inside a `Column`:
//! [`quadraui::TextDisplay::measure`] wraps its lines to the real
//! available width, instead of always reporting one row per buffer
//! line, so a `Column` sizing a wrapped `text()` to its content gives it
//! the height it actually paints at — the fix for a content-sized line
//! that wraps getting zero height and never painting (TUI and native
//! share the same `quadraui::TextDisplay::measure`, so this one fix
//! covers both).
//!
//! Drives the real `event -> handle -> render` path through the headless
//! `app::Run` + `TuiDriver`, the app layer's own `text()`/`column()`
//! builders (`size: "content"` by default, mirroring the Python/Node
//! `Text`/`Column`).

use quadraui::prelude::*;
use quadraui::tui::testing::TuiDriver;

const MESSAGE: &str = "Send a request to see its response here.";

struct ContentSizedText {
    padding: f32,
}

impl View for ContentSizedText {
    type Msg = ();
    fn view(&self) -> Node<()> {
        column([text(MESSAGE)]).padding(self.padding)
    }
    fn update(&mut self, _: ()) -> Command {
        Command::None
    }
}

/// Unpadded: at 40 columns the message (40 characters) still wraps onto
/// two rows, because `TextDisplay` reserves one column for its
/// wrap-marker gutter, leaving only 39 usable columns. A `Column` that
/// measured its `Content` child unwrapped would give it a 1-row rect,
/// and the display's own auto-scroll (anchored to the bottom, looking
/// for the one row that fits) would scroll straight past its only line,
/// painting nothing at all.
#[test]
fn a_wrapped_content_sized_text_paints_both_rows_in_a_column() {
    let driver = TuiDriver::new(Run::new(ContentSizedText { padding: 0.0 }), 40, 10);
    assert!(
        driver.screen_contains("Send a request to see its response"),
        "{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("here."),
        "the wrapped second row should paint too:\n{}",
        driver.screen()
    );
}

/// Padding narrows the column's inner width further, so the same message
/// wraps onto more rows; the `Column` still has to measure the wrapped
/// height correctly to paint any of it rather than scrolling past it.
#[test]
fn a_wrapped_content_sized_text_paints_inside_a_padded_column() {
    let driver = TuiDriver::new(Run::new(ContentSizedText { padding: 12.0 }), 40, 10);
    assert!(
        driver.screen_contains("Send a request"),
        "{}",
        driver.screen()
    );
    assert!(
        driver.screen_contains("here."),
        "the wrapped tail should paint too, covering the full wrapped \
         height in the padded case:\n{}",
        driver.screen()
    );
}
