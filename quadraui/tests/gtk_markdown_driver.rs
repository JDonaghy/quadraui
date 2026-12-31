#![cfg(feature = "gtk")]
//! Headless `GtkDriver` conformance test for the `Markdown` widget's
//! pixel-backend paint path (`src/primitives/markdown.rs`): a heading
//! row paints taller than a body row, and a link painted below several
//! headings is hit exactly where it is painted — the acceptance bar for
//! the GTK slice of the markdown-widget work.
//!
//! Reuses `examples/common/markdown_demo.rs` — the same `AppLogic` the
//! `gtk_markdown` example runs — rather than a bespoke fixture, so this
//! test and the example can't drift apart. Driven through the real
//! `event -> handle -> render` path on the in-memory GTK (Cairo/Pango)
//! backend, same as every other `gtk_*_driver.rs` file.

use quadraui::gtk::testing::GtkDriver;

#[path = "../examples/common/markdown_demo.rs"]
mod markdown_demo;

use markdown_demo::MarkdownDemo;

const W: i32 = 640;
const H: i32 = 1200;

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
