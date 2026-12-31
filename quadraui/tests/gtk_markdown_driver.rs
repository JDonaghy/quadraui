#![cfg(feature = "gtk")]
//! Headless `GtkDriver` conformance test for the `Markdown` widget's
//! pixel-backend paint path (`src/primitives/markdown.rs`): a heading
//! row paints taller than a body row, a link painted below several
//! headings (or on its own wrapped continuation row) is hit exactly
//! where it is painted, a long paragraph word-wraps within the widget's
//! own width and re-wraps on resize, a pipe table's columns line up in
//! every row even with a bold header, and scrolling still reaches the
//! document's last line once wrapping adds rows — the acceptance bar
//! for the GTK slice of the markdown-widget work.
//!
//! Reuses `examples/common/markdown_demo.rs` — the same `AppLogic` the
//! `gtk_markdown` example runs — rather than a bespoke fixture, so this
//! test and the example can't drift apart. Driven through the real
//! `event -> handle -> render` path on the in-memory GTK (Cairo/Pango)
//! backend, same as every other `gtk_*_driver.rs` file.

use quadraui::gtk::testing::GtkDriver;
use quadraui::{Point, ScrollDelta, UiEvent};

#[path = "../examples/common/markdown_demo.rs"]
mod markdown_demo;

use markdown_demo::MarkdownDemo;

const W: i32 = 640;
const H: i32 = 1200;

/// The demo's long paragraph (`markdown_demo::DOC`), joined into one
/// line the way the markdown renderer treats it — the needle every
/// paragraph-wrap test below matches wrapped rows against.
const PARAGRAPH: &str =
    "This paragraph is long enough to wrap across several rows at the widget's \
own width, re-flowing whenever the terminal is resized, breaking only at word boundaries rather \
than mid-word.";

/// Painted rows that are fragments of [`PARAGRAPH`] — long enough
/// (`> 10` chars) that a coincidental short match elsewhere in the
/// document can't slip in.
fn paragraph_rows(driver: &GtkDriver<MarkdownDemo>) -> Vec<String> {
    driver
        .painted_texts()
        .into_iter()
        .filter(|t| t.len() > 10 && PARAGRAPH.contains(*t))
        .map(str::to_string)
        .collect()
}

#[test]
fn h1_heading_row_paints_taller_than_a_body_row() {
    let driver = GtkDriver::new(MarkdownDemo::new(), W, H);
    let heading = driver
        .find_bounds("Markdown widget demo")
        .expect("the H1 heading should be painted");
    let body = driver
        .find_bounds("This paragraph is long enough")
        .expect("the body paragraph should be painted");
    assert!(
        heading.height > body.height,
        "the H1 row ({} tall) should be taller than a body row ({} tall)",
        heading.height,
        body.height,
    );
}

#[test]
fn a_second_heading_also_paints_taller_than_a_body_row_at_its_own_scale() {
    let driver = GtkDriver::new(MarkdownDemo::new(), W, H);
    let h1 = driver
        .find_bounds("Markdown widget demo")
        .expect("the H1 heading should be painted");
    let h2 = driver
        .find_bounds("See also")
        .expect("the H2 heading should be painted");
    let body = driver
        .find_bounds("This paragraph is long enough")
        .expect("the body paragraph should be painted");
    assert!(
        h2.height > body.height,
        "the H2 row ({} tall) should be taller than a body row ({} tall)",
        h2.height,
        body.height,
    );
    assert!(
        h1.height > h2.height,
        "the H1 row ({} tall) should be taller than the H2 row ({} tall) — H1 scales more",
        h1.height,
        h2.height,
    );
}

#[test]
fn a_link_below_several_headings_is_hit_where_it_is_painted() {
    let mut driver = GtkDriver::new(MarkdownDemo::new(), W, H);
    // The link sits after both `# Markdown widget demo` and `## See
    // also` in the demo's document — see `markdown_demo::DOC`.
    let (x, y) = driver
        .find("the quadraui repo")
        .expect("the link's text should be painted");
    driver.click(x, y);
    assert!(
        driver
            .app()
            .clicked_links
            .iter()
            .any(|url| url == "https://example.com/quadraui"),
        "a click on the link's painted position should report its URL: {:?}",
        driver.app().clicked_links,
    );
}

#[test]
fn a_click_just_above_the_link_does_not_report_it() {
    let mut driver = GtkDriver::new(MarkdownDemo::new(), W, H);
    let link = driver
        .find_bounds("the quadraui repo")
        .expect("the link's text should be painted");
    // One row above the link's own box — a plain line, not the link.
    driver.click(link.x + 1.0, link.y - link.height);
    assert!(
        driver.app().clicked_links.is_empty(),
        "a click above the link must not report it: {:?}",
        driver.app().clicked_links
    );
}

#[test]
fn a_long_paragraph_wraps_into_several_rows_each_within_the_widgets_width() {
    let driver = GtkDriver::new(MarkdownDemo::new(), W, H);
    let rows = paragraph_rows(&driver);
    assert!(
        rows.len() > 1,
        "the long paragraph must wrap into multiple rows: {rows:?}"
    );
    for row in &rows {
        let bounds = driver
            .find_bounds(row)
            .unwrap_or_else(|| panic!("row {row:?} should be painted"));
        assert!(
            bounds.width <= W as f32,
            "row {row:?} ({}px wide) overflows the widget's own width",
            bounds.width
        );
        assert!(
            !row.starts_with(' '),
            "row {row:?} must not start with a stray space — word-boundary wrap only"
        );
    }
}

#[test]
fn narrowing_the_widget_adds_wrapped_rows_to_the_long_paragraph() {
    let wide = GtkDriver::new(MarkdownDemo::new(), 640, H);
    let narrow = GtkDriver::new(MarkdownDemo::new(), 320, H);
    let wide_rows = paragraph_rows(&wide).len();
    let narrow_rows = paragraph_rows(&narrow).len();
    assert!(
        narrow_rows > wide_rows,
        "narrowing the widget must add wrapped rows: wide={wide_rows} narrow={narrow_rows}"
    );
}

#[test]
fn a_link_on_a_wrapped_continuation_row_is_hit_where_it_is_painted() {
    // At this width the lead-in clause ("This project is open source;
    // see") fills the paragraph's first row on its own, pushing the
    // link onto a continuation row — see `markdown_demo::DOC`'s `## See
    // also` section.
    let mut driver = GtkDriver::new(MarkdownDemo::new(), 220, H);
    let lead_in = driver
        .find_bounds("open source")
        .expect("the lead-in clause should be painted");
    let link = driver
        .find_bounds("the quadraui repo")
        .expect("the link's text should be painted");
    assert!(
        link.y > lead_in.y,
        "the link must sit on a continuation row below the lead-in's own row: \
         lead_in={lead_in:?} link={link:?}"
    );
    let (x, y) = driver
        .find("the quadraui repo")
        .expect("the link's text should be painted");
    driver.click(x, y);
    assert!(
        driver
            .app()
            .clicked_links
            .iter()
            .any(|url| url == "https://example.com/quadraui"),
        "a click on the wrapped link's painted position should report its URL: {:?}",
        driver.app().clicked_links,
    );
}

#[test]
fn table_column_separators_share_the_same_x_in_every_row_even_with_a_bold_header() {
    let driver = GtkDriver::new(MarkdownDemo::new(), W, H);
    let header_col1 = driver
        .find_bounds("Column")
        .expect("the bold header's first cell should be painted");
    let header_col2 = driver
        .find_bounds("Value")
        .expect("the bold header's second cell should be painted");
    let body1_col1 = driver
        .find_bounds("alpha")
        .expect("the first body row's first cell should be painted");
    let body1_col2 = driver
        .find_bounds("10")
        .expect("the first body row's second cell should be painted");
    let body2_col1 = driver
        .find_bounds("beta")
        .expect("the second body row's first cell should be painted");
    let body2_col2 = driver
        .find_bounds("250")
        .expect("the second body row's second cell should be painted");

    // Sub-pixel tolerance only — the table paints in the editor
    // (monospace) font specifically so every row's columns fall at the
    // same x regardless of a bold header or differently-sized cells.
    let close = |a: f32, b: f32| (a - b).abs() <= 1.0;
    assert!(
        close(header_col1.x, body1_col1.x) && close(header_col1.x, body2_col1.x),
        "column 1 must start at the same x in every row: header={} body1={} body2={}",
        header_col1.x,
        body1_col1.x,
        body2_col1.x,
    );
    assert!(
        close(header_col2.x, body1_col2.x) && close(header_col2.x, body2_col2.x),
        "column 2 must start at the same x in every row: header={} body1={} body2={}",
        header_col2.x,
        body1_col2.x,
        body2_col2.x,
    );
}

#[test]
fn scrolling_reaches_the_documents_last_line_once_wrapping_adds_rows() {
    let mut driver = GtkDriver::new(MarkdownDemo::new(), W, 300);
    assert!(
        !driver.screen_contains("END-OF-DOCUMENT"),
        "the last line should not be visible before scrolling"
    );
    for _ in 0..500 {
        driver.dispatch(UiEvent::Scroll {
            widget: None,
            position: Point::new(2.0, 2.0),
            delta: ScrollDelta { x: 0.0, y: -1.0 },
        });
    }
    assert!(
        driver.screen_contains("END-OF-DOCUMENT"),
        "scrolling all the way down should reach the document's last line"
    );
}
