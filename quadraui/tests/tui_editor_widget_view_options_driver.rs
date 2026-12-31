#![cfg(feature = "tui")]
//! `TuiDriver` end-to-end coverage for `:set number`/`:set wrap` on the
//! `tui_editor_widget` example's `EditorDemo`, pulled in through the
//! same `#[path]` include `tests/tui_example_driver.rs`'s own
//! `editor_widget_*` tests use, with its own small `editor_driver`/
//! `focus_editor`/`run_ex_command` copies.
//!
//! Drives the real `event -> handle -> render` path on the headless
//! backend: scripts `:set nonumber`/`:set number` and F4 through the
//! focused vim editor and asserts on the rendered screen plus
//! `EditorWidget::line_numbers`, never a hardcoded coordinate.

use quadraui::tui::testing::TuiDriver;
use quadraui::NamedKey;

#[path = "../examples/common/editor_widget.rs"]
mod editor_widget_ex;

fn editor_driver() -> TuiDriver<quadraui::app::Run<editor_widget_ex::EditorDemo>> {
    TuiDriver::new(
        quadraui::app::Run::new(editor_widget_ex::EditorDemo::new()),
        60,
        12,
    )
}

/// Clicks the editor's first line, just right of its text, giving it
/// keyboard focus.
fn focus_editor(driver: &mut TuiDriver<quadraui::app::Run<editor_widget_ex::EditorDemo>>) {
    let (x, y) = driver.find("fn main").expect("editor text painted");
    driver.click(x, y);
}

/// Types `:` + `command` + Enter into the focused vim editor.
fn run_ex_command(
    driver: &mut TuiDriver<quadraui::app::Run<editor_widget_ex::EditorDemo>>,
    command: &str,
) {
    driver.type_char(':');
    for c in command.chars() {
        driver.type_char(c);
    }
    driver.press_named(NamedKey::Enter);
}

#[test]
fn set_nonumber_removes_the_gutter_and_set_number_restores_it() {
    let mut driver = editor_driver();
    focus_editor(&mut driver);
    assert!(
        driver.screen_contains("1 fn main"),
        "gutter shown by default:\n{}",
        driver.screen()
    );
    assert!(driver.app().editor.line_numbers());

    run_ex_command(&mut driver, "set nonumber");
    assert!(!driver.app().editor.line_numbers());
    let screen = driver.screen();
    assert!(screen.contains("fn main"), "{screen}");
    assert!(
        !screen.contains("1 fn main"),
        "gutter digit must be gone:\n{screen}"
    );

    run_ex_command(&mut driver, "set number");
    assert!(driver.app().editor.line_numbers());
    assert!(
        driver.screen_contains("1 fn main"),
        "gutter restored:\n{}",
        driver.screen()
    );
}

#[test]
fn set_number_query_reports_without_switching() {
    let mut driver = editor_driver();
    focus_editor(&mut driver);
    run_ex_command(&mut driver, "set number?");
    assert!(driver.app().editor.line_numbers(), "query never switches");
    assert_eq!(driver.app().editor.message(), Some("number"));

    run_ex_command(&mut driver, "set nonumber");
    run_ex_command(&mut driver, "set number?");
    assert!(!driver.app().editor.line_numbers());
    assert_eq!(driver.app().editor.message(), Some("nonumber"));
}

#[test]
fn f4_toggles_the_gutter_the_same_way_set_number_does() {
    let mut driver = editor_driver();
    focus_editor(&mut driver);
    assert!(driver.app().editor.line_numbers());

    driver.press_named(NamedKey::F(4));
    assert!(!driver.app().editor.line_numbers());
    assert!(!driver.screen_contains("1 fn main"), "{}", driver.screen());

    driver.press_named(NamedKey::F(4));
    assert!(driver.app().editor.line_numbers());
    assert!(driver.screen_contains("1 fn main"), "{}", driver.screen());
}
