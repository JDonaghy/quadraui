#![cfg(feature = "tui")]
//! Black-box `TuiDriver` test for `Markdown` on the widget contract: the
//! rendered source paints through the composed `TextDisplay`, a press on
//! a link line reports `UiEvent::RichTextLinkClicked`, and the wheel
//! scrolls through the display's own `TextDisplayEvent::Scrolled`, which
//! this app applies onto `Markdown::scroll_offset`.
//!
//! Also covers the TUI-specific story: nested lists indent per level, a
//! table paints as bordered cells rather than raw `|---|` syntax, a long
//! paragraph wraps at word boundaries at the widget's own width without
//! falling through to `TextDisplay`'s log-style continuation marker, and
//! scrolling reaches the last line of a document that mixes headings with
//! wrapped body text.

use crate::one_widget;

use quadraui::{Markdown, Point, Rect, ScrollDelta, TextDisplayEvent, UiEvent, WidgetId};

fn apply(md: &mut Markdown, event: &UiEvent) -> bool {
    match event {
        UiEvent::TextDisplay(_, TextDisplayEvent::Scrolled { new_offset }) => {
            md.scroll_offset = *new_offset;
            true
        }
        _ => false,
    }
}

const AREA: Rect = Rect::new(0.0, 0.0, 40.0, 6.0);

fn row_of(screen: &str, needle: &str) -> Option<usize> {
    screen.lines().position(|line| line.contains(needle))
}

#[test]
fn a_press_on_a_link_reports_its_url() {
    let md = Markdown::new(
        WidgetId::new("readme"),
        "Intro text\n\nRead [the docs](https://example.com/docs) now\n",
    );
    let mut driver = one_widget::driver(md, AREA, 40, 6, apply);
    let screen = driver.screen();
    assert!(screen.contains("Intro text"), "{screen}");
    let row = row_of(&screen, "the docs").expect("link line is painted");

    driver.click(2.0, row as f32);
    assert!(
        driver.app().events.iter().any(|e| matches!(
            e,
            UiEvent::RichTextLinkClicked(_, url) if url == "https://example.com/docs"
        )),
        "{:?}",
        driver.app().events
    );
}

#[test]
fn the_wheel_scrolls_the_rendered_document() {
    let source: String = (0..30).map(|i| format!("line {i}\n\n")).collect();
    let mut driver = one_widget::driver(
        Markdown::new(WidgetId::new("readme"), source),
        AREA,
        40,
        6,
        apply,
    );
    assert!(driver.screen_contains("line 0"), "{}", driver.screen());
    for _ in 0..4 {
        driver.dispatch(UiEvent::Scroll {
            widget: None,
            position: Point::new(2.0, 2.0),
            delta: ScrollDelta { x: 0.0, y: -1.0 },
        });
    }
    assert_eq!(driver.app().widget.scroll_offset, 4);
    assert!(!driver.screen_contains("line 0"), "{}", driver.screen());
}

// ─── wrap, nested lists, tables, scroll-to-end ─────────────────────────────

#[test]
fn nested_bullets_indent_further_at_each_level() {
    let md = Markdown::new(WidgetId::new("md"), "- top\n  - nested\n    - deeper\n");
    let driver = one_widget::driver(md, AREA, 40, 6, apply);
    let screen = driver.screen();

    // `bullet_marker` cycles glyphs by nesting level: • (0), ◦ (1), ▪ (2).
    let top_col = screen
        .lines()
        .find_map(|l| l.find('\u{2022}'))
        .expect("top-level bullet glyph painted");
    let nested_col = screen
        .lines()
        .find_map(|l| l.find('\u{25E6}'))
        .expect("nested bullet glyph painted");
    let deeper_col = screen
        .lines()
        .find_map(|l| l.find('\u{25AA}'))
        .expect("doubly nested bullet glyph painted");

    assert!(
        nested_col > top_col,
        "a nested bullet should sit further right than its parent:\n{screen}"
    );
    assert!(
        deeper_col > nested_col,
        "a doubly nested bullet should sit further right than its parent:\n{screen}"
    );
}

#[test]
fn a_table_renders_as_box_drawing_cells_never_the_raw_separator_line() {
    let md = Markdown::new(
        WidgetId::new("md"),
        "| Name | Value |\n|---|---|\n| alpha | 1 |\n| beta | 22 |\n",
    );
    let driver = one_widget::driver(md, AREA, 40, 6, apply);
    let screen = driver.screen();

    assert!(
        screen.contains("Name"),
        "header text should paint:\n{screen}"
    );
    assert!(
        screen.contains("alpha"),
        "body cell text should paint:\n{screen}"
    );
    assert!(
        screen.contains("beta"),
        "body cell text should paint:\n{screen}"
    );
    assert!(
        screen.contains('\u{2502}'),
        "cells should be bordered by the │ column rule:\n{screen}"
    );
    assert!(
        screen.contains('\u{2500}') && screen.contains('\u{251c}'),
        "the header/body separator should be a box-drawing rule (├──┼──┤), not raw dashes:\n{screen}"
    );
    assert!(
        !screen.lines().any(|l| l.contains("---")),
        "the raw |---| markdown separator syntax must never paint:\n{screen}"
    );
}

#[test]
fn a_long_paragraph_wraps_at_word_boundaries_without_the_log_continuation_marker() {
    let source =
        "This paragraph definitely needs more than twenty columns to fit on one single row.\n";
    let narrow = Rect::new(0.0, 0.0, 20.0, 8.0);
    let md = Markdown::new(WidgetId::new("md"), source);
    let driver = one_widget::driver(md, narrow, 20, 8, apply);
    let screen = driver.screen();

    // Every word from the source still appears intact on some single row —
    // word-boundary wrap, not a mid-word hard split.
    for word in [
        "This",
        "paragraph",
        "definitely",
        "columns",
        "single",
        "row.",
    ] {
        assert!(
            driver.screen_contains(word),
            "word {word:?} should survive intact across the wrap:\n{screen}"
        );
    }
    // `TextDisplay`'s own generic wrap prefixes a continuation row with
    // U+21B3; markdown prose wraps through the renderer's own word-wrap
    // instead, so that marker must never appear.
    assert!(
        !screen.contains('\u{21B3}'),
        "markdown prose wrap must not fall through to TextDisplay's log-style \
         continuation marker:\n{screen}"
    );
}

#[test]
fn scroll_reaches_the_last_line_of_a_document_with_headings_and_wrapped_text() {
    let long_paragraph: String = (0..40).map(|_| "word ").collect();
    let source = format!("# Heading\n\n{long_paragraph}\n\nEND-OF-DOCUMENT\n");
    let narrow = Rect::new(0.0, 0.0, 20.0, 5.0);
    let md = Markdown::new(WidgetId::new("md"), source);
    let mut driver = one_widget::driver(md, narrow, 20, 5, apply);

    assert!(driver.screen_contains("Heading"), "{}", driver.screen());
    assert!(
        !driver.screen_contains("END-OF-DOCUMENT"),
        "{}",
        driver.screen()
    );

    for _ in 0..200 {
        driver.dispatch(UiEvent::Scroll {
            widget: None,
            position: Point::new(2.0, 2.0),
            delta: ScrollDelta { x: 0.0, y: -1.0 },
        });
    }
    assert!(
        driver.screen_contains("END-OF-DOCUMENT"),
        "scrolling all the way down should reach the document's last line:\n{}",
        driver.screen()
    );

    let offset_at_bottom = driver.app().widget.scroll_offset;
    driver.dispatch(UiEvent::Scroll {
        widget: None,
        position: Point::new(2.0, 2.0),
        delta: ScrollDelta { x: 0.0, y: -1.0 },
    });
    assert_eq!(
        driver.app().widget.scroll_offset,
        offset_at_bottom,
        "scrolling past the end should clamp rather than keep advancing"
    );
}
