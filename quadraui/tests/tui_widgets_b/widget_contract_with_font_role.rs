#![cfg(feature = "tui")]
//! Widget-contract coverage for `WithFontRole`, the wrapper a host uses to
//! paint one instance of a widget in a font role of its choosing (a
//! `TextDisplay` holding code, opted into the monospace editor font).
//!
//! Two halves:
//!
//! - **Routing.** The wrapped display reaches the frame as a type-erased
//!   `Surface::Widget` and is registered in the app's `FrameTree`; a
//!   `TuiDriver` drives real input through the runtime and asserts the
//!   app receives the display's own `UiEvent::TextDisplay` scroll events
//!   and repaints, exactly as for a bare display.
//! - **Metrics.** On a pixel-unit `LayoutCtx` whose chrome and editor
//!   fonts differ, a bare display lays its rows out on the chrome pitch
//!   and reports `FontRole::Chrome`, while the wrapped one reports
//!   `FontRole::Editor` and lays out (and measures) on the editor pitch —
//!   the grid the backend's editor-font surface paints it on.

use quadraui::primitive::{LayoutCtx, Size};
use quadraui::primitives::text_display::TextDisplayPrimitiveLayout;
use quadraui::tui::testing::TuiDriver;
use quadraui::{
    AppLogic, Backend, Decoration, FontRole, FrameTree, NamedKey, Primitive, Reaction, Rect,
    ScreenLayout, StyledSpan, Surface, TextDisplay, TextDisplayEvent, TextDisplayLine, UiEvent,
    WidgetId, WithFontRole,
};

const COLS: u16 = 24;
const ROWS: u16 = 6;
const AREA: Rect = Rect::new(0.0, 0.0, 20.0, 5.0);

fn display_id() -> WidgetId {
    WidgetId::new("display:yaml")
}

fn line(text: &str) -> TextDisplayLine {
    TextDisplayLine {
        spans: vec![StyledSpan::plain(text)],
        decoration: Decoration::Normal,
        timestamp: None,
    }
}

fn display(count: usize) -> TextDisplay {
    TextDisplay {
        id: display_id(),
        lines: (0..count).map(|i| line(&format!("K{i:02}: v"))).collect(),
        scroll_offset: 0,
        items_window: None,
        auto_scroll: false,
        max_lines: 0,
        has_focus: true,
        title: None,
        show_scrollbar: true,
    }
}

/// One monospace YAML-style pane, plus the scroll offsets the app saw.
struct MonospaceApp {
    display: TextDisplay,
    offsets: Vec<usize>,
}

impl MonospaceApp {
    fn pane(&self) -> WithFontRole<TextDisplay> {
        WithFontRole::monospace(self.display.clone())
    }
}

impl AppLogic for MonospaceApp {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let mut frame = ScreenLayout::new();
        frame.push(Surface::Widget {
            rect: AREA,
            widget: Box::new(self.pane()),
        });
        frame.draw(backend);
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        let mut tree = FrameTree::new();
        tree.push(display_id(), AREA, Box::new(self.pane()));
        tree
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        if let UiEvent::TextDisplay(_, TextDisplayEvent::Scrolled { new_offset }) = event {
            self.offsets.push(new_offset);
            self.display.scroll_offset = new_offset;
        }
        Reaction::Redraw
    }
}

#[test]
fn a_wrapped_display_paints_and_routes_like_the_bare_one() {
    let app = MonospaceApp {
        display: display(20),
        offsets: Vec::new(),
    };
    let mut driver = TuiDriver::new(app, COLS, ROWS);
    assert!(driver.screen_contains("K00: v"), "{}", driver.screen());

    // Focus the pane through the routing engine, then page it down.
    let k01 = driver.find_bounds("K01").expect("K01 painted");
    driver.click(k01.x, k01.y);
    driver.press_named(NamedKey::PageDown);

    assert_eq!(
        driver.app().offsets,
        vec![5],
        "PageDown on the wrapped pane must reach the app as the display's \
         own Scrolled event: {}",
        driver.screen()
    );
    assert!(driver.screen_contains("K05: v"), "{}", driver.screen());
    assert!(!driver.screen_contains("K00: v"), "{}", driver.screen());
}

/// A pixel-unit ctx whose editor rows are taller than its chrome text
/// rows, and whose measurer reports a different advance per role.
fn split_font_ctx<'a>(measurer: &'a dyn Fn(&str, FontRole) -> f32) -> LayoutCtx<'a> {
    LayoutCtx::new(20.0, 8.0, false)
        .with_chrome_text_line_height(20.0)
        .with_editor_line_height(30.0)
        .with_measurer(measurer)
}

fn per_role_width(text: &str, role: FontRole) -> f32 {
    let n = text.chars().count() as f32;
    match role {
        FontRole::Editor => 10.0 * n,
        FontRole::Icon => 3.0 * n,
        FontRole::Chrome | FontRole::ChromeBold => 7.0 * n,
    }
}

fn row_pitch(layout: &TextDisplayPrimitiveLayout) -> f32 {
    let rows = &layout.layout.visible_lines;
    rows[1].bounds.y - rows[0].bounds.y
}

#[test]
fn a_bare_display_lays_out_on_the_chrome_pitch() {
    let ctx = split_font_ctx(&per_role_width);
    let td = display(10);

    assert_eq!(td.font_role(), FontRole::Chrome);
    let layout = Primitive::layout(&td, &ctx, Rect::new(0.0, 0.0, 200.0, 200.0));
    assert_eq!(row_pitch(&layout), 20.0);
}

#[test]
fn a_monospace_display_lays_out_and_measures_on_the_editor_pitch() {
    let ctx = split_font_ctx(&per_role_width);
    let td = WithFontRole::monospace(display(10));

    assert_eq!(td.font_role(), FontRole::Editor);
    let layout = Primitive::layout(&td, &ctx, Rect::new(0.0, 0.0, 200.0, 200.0));
    assert_eq!(row_pitch(&layout), 30.0);

    let bare = Primitive::measure(&display(10), &ctx, Size::new(200.0, 1000.0));
    let mono = td.measure(&ctx, Size::new(200.0, 1000.0));
    assert_eq!(bare.height, Some(10.0 * 20.0));
    assert_eq!(mono.height, Some(10.0 * 30.0));
}

#[test]
fn in_font_role_answers_text_metrics_in_the_chosen_role() {
    let ctx = split_font_ctx(&per_role_width);
    ctx.in_font_role(FontRole::Editor, |ctx| {
        assert_eq!(ctx.text_line_height(FontRole::Chrome), 30.0);
        assert_eq!(ctx.text_width("ab", FontRole::Chrome), 20.0);
        assert_eq!(ctx.text_width("ab", FontRole::ChromeBold), 20.0);
        // An icon glyph keeps its own face.
        assert_eq!(ctx.text_width("ab", FontRole::Icon), 6.0);
        // The row unit (and so the pixel-vs-cell discriminator) is kept.
        assert_eq!(ctx.line_height, 20.0);
    });
    ctx.in_font_role(FontRole::Chrome, |ctx| {
        assert_eq!(ctx.editor_line_height(), 20.0);
        assert_eq!(ctx.text_width("ab", FontRole::Editor), 14.0);
    });
}
