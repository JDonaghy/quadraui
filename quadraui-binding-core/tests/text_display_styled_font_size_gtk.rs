//! A `"style"` key's `font_size` on a wire layout-tree leaf, large enough
//! to widen [`quadraui::TextDisplay`]'s row pitch
//! (`resolved_row_pitch` in `quadraui::primitives::text_display`), reaches
//! a `"Content"`-sized `"column"` child through exactly the production
//! path a real binding takes: [`decode_render_output`] decodes the wire
//! tree, [`paint_layout`] measures the leaf (via
//! `LayoutNode::Styled`'s ambient-override push and
//! `quadraui_binding_core::render::natural_size`'s own leaf arm) to size
//! the column child's box, then paints it. `natural_size`'s leaf arm
//! attaches the ambient style override to its `DynLayoutCtx` so that box
//! is sized to the same widened row the leaf actually paints, instead of
//! the theme's plain line height it would otherwise be too short to fit.
#![cfg(feature = "gtk")]

use quadraui::gtk::testing::GtkDriver;
use quadraui::{AppLogic, Backend, Reaction, Rect, UiEvent};
use quadraui_binding_core::{decode_render_output, paint_layout, RenderOutput};
use serde_json::{json, Value};

struct StyledHeadingApp {
    value: Value,
}

impl AppLogic for StyledHeadingApp {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let mut hits = Vec::new();
        let RenderOutput::Tree(node) =
            decode_render_output("test", &self.value).expect("valid render payload")
        else {
            panic!("expected a layout-tree render payload");
        };
        let viewport = backend.viewport();
        let area = Rect::new(0.0, 0.0, viewport.width, viewport.height);
        paint_layout(backend, area, &node, &mut hits);
    }

    fn handle(&mut self, _event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        Reaction::Continue
    }
}

/// A `font_size` large enough to widen the row (the theme's default
/// chrome line height is well under 40 logical pixels) centred in a
/// `"column"` much taller than one row still paints: `natural_size`'s
/// leaf arm sizes the `"Content"` child to the same widened pitch
/// `layout`/`paint` use, instead of the theme's plain line height.
#[test]
fn styled_text_display_content_sized_in_a_column_paints_its_widened_row() {
    let value = json!({
        "column": [
            {
                "id": "heading",
                "size": "Content",
                "text_display": {
                    "id": "heading",
                    "lines": [{
                        "spans": [
                            {"text": "Parity Fixture", "fg": null, "bg": null, "bold": true},
                        ],
                    }],
                },
                "style": {"font_size": 40.0},
            },
        ],
        "align": "center",
    });
    let driver = GtkDriver::new(StyledHeadingApp { value }, 200, 240);
    assert!(
        driver.screen_contains("Parity Fixture"),
        "a style override's widened row pitch must reach the column's own \
         content-sizing measure, not just layout/paint, or the heading is \
         dropped as overflowing its own (too-short) box: {:?}",
        driver.painted_texts(),
    );
}
