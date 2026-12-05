#![cfg(feature = "tui")]
//! Black-box coverage for TUI px → cell rounding: a stacked layout's
//! `padding`/`margin`/`gap` are surface-native pixels that the same app
//! writes for every backend; on `TuiBackend`
//! [`quadraui::layout::stack::quantise_spacing_horizontal`]/
//! [`quantise_spacing_vertical`] shrink them against a nominal 8×16 cell
//! by rounding to the **nearest** whole cell per axis, not always up —
//! so a small native-looking gap (4px, Bruno-sized) collapses to zero
//! cells instead of costing a whole blank row/column on every stacked
//! layout that uses it. A size constraint (`Fixed`/`min`/`max`/a grid
//! track) is unaffected: it keeps rounding up via
//! [`quantise_horizontal`]/[`quantise_vertical`].
//!
//! The first two tests drive the real `event -> handle -> render` path
//! through the headless `app::Run` + `TuiDriver` (CLAUDE.md's testing
//! tier for a layout behaviour change); the third exercises
//! [`quadraui::layout::stack::EdgeInsets`] directly, the lowest-level
//! public seam for an asymmetric `padding: {x, y}` value, since the
//! `app::Node` builder only exposes a uniform `padding(px)` today.

use quadraui::layout::stack::EdgeInsets;
use quadraui::prelude::*;
use quadraui::tui::testing::TuiDriver;
use quadraui::Rect;

/// `TuiBackend::char_width`/`line_height`'s own values — the
/// architectural `1.0` that flags a cell-grid backend and sends
/// `quantise_spacing_horizontal`/`quantise_spacing_vertical` through the
/// nominal 8×16-cell fallback instead of a real font measurement.
const TUI_CHAR_WIDTH: f32 = 1.0;
const TUI_LINE_HEIGHT: f32 = 1.0;

struct TwoLines {
    gap: f32,
}

impl View for TwoLines {
    type Msg = ();
    fn view(&self) -> Node<()> {
        column([text("first").content(), text("second").content()]).gap(self.gap)
    }
    fn update(&mut self, _: ()) -> Command {
        Command::None
    }
}

/// The row `needle` is painted on, read off [`TuiDriver::find`]'s
/// cell-centered `y` (`row + 0.5`).
fn row_of(driver: &TuiDriver<Run<TwoLines>>, needle: &str) -> usize {
    let (_, y) = driver
        .find(needle)
        .unwrap_or_else(|| panic!("{needle:?} not on screen:\n{}", driver.screen()));
    y as usize
}

#[test]
fn a_4px_gap_collapses_to_zero_rows_between_text_children() {
    // round(4 / 16) = round(0.25) = 0: the two lines land on adjacent
    // rows with no blank row between them.
    let driver = TuiDriver::new(Run::new(TwoLines { gap: 4.0 }), 20, 5);
    let first = row_of(&driver, "first");
    let second = row_of(&driver, "second");
    assert_eq!(second, first + 1, "{}", driver.screen());
}

#[test]
fn a_16px_gap_leaves_exactly_one_blank_row() {
    // round(16 / 16) = 1: the two lines are separated by exactly one
    // blank row.
    let driver = TuiDriver::new(Run::new(TwoLines { gap: 16.0 }), 20, 5);
    let first = row_of(&driver, "first");
    let second = row_of(&driver, "second");
    assert_eq!(second, first + 2, "{}", driver.screen());
    let blank_row = driver
        .screen()
        .lines()
        .nth(first + 1)
        .unwrap_or_default()
        .trim()
        .to_string();
    assert!(
        blank_row.is_empty(),
        "the row between the two lines is blank:\n{}",
        driver.screen()
    );
}

#[test]
fn padding_xy_gives_the_documented_per_axis_cell_insets_on_tui() {
    // `{x: 12, y: 8}` -- round(12 / 8) = 2 columns each side. `y: 8` is
    // exactly the tie point for the vertical axis (half of the nominal
    // 16px cell): round(8 / 16) = round(0.5) = 1 row each side, ties
    // rounding up rather than down.
    let area = Rect::new(0.0, 0.0, 80.0, 24.0);
    let insets = EdgeInsets::xy(12.0, 8.0);
    let inset = insets.inset(area, TUI_CHAR_WIDTH, TUI_LINE_HEIGHT);
    assert_eq!(inset, Rect::new(2.0, 1.0, 80.0 - 4.0, 24.0 - 2.0));
}
