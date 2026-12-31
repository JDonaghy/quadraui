//! Backend-agnostic `AppLogic` for the [`Markdown`] widget demo
//! ([`tui_markdown`] / `gtk_markdown`).
//!
//! [`MarkdownDemo`] paints a single [`Markdown`] over the full viewport and
//! registers it in the frame tree, so the runtime routes every wheel and
//! link click to it the same way a real host would. The document is long
//! and deliberately wide enough to exercise:
//!
//! - two headings (`# Markdown widget demo`, `## See also`) at different
//!   scales;
//! - a nested bullet list (three levels, a different marker glyph per
//!   level);
//! - a pipe table (aligned columns, bold header, box-drawing borders —
//!   never the raw `|---|` separator line);
//! - a fenced code block;
//! - a long paragraph that word-wraps at the widget's own width and
//!   re-wraps on resize;
//! - a link, below both headings, clickable through
//!   [`UiEvent::RichTextLinkClicked`];
//! - a distinctive last line, so scrolling to the bottom of the document
//!   is visibly verifiable.
//!
//! The same `AppLogic` drives every backend; the per-backend runner files
//! are ~3 lines each. On TUI the document is pre-wrapped to the terminal's
//! own column width; on GTK (and, through the same shared painter, macOS
//! and Win) headings paint at their scaled size in rows tall enough for
//! them, body text in the proportional UI font and the fenced block in
//! the editor font — see `quadraui::primitives::markdown`'s module doc.
//!
//! - mouse wheel — scroll (the widget is reached by pointer, not focus)
//! - click the link — reports `UiEvent::RichTextLinkClicked`
//! - `q` / `Esc` — quit

use quadraui::{
    AppLogic, Backend, FrameTree, Key, Markdown, NamedKey, Reaction, Rect, ScreenLayout, Surface,
    TextDisplayEvent, UiEvent, WidgetId,
};
use std::cell::Cell;

/// The markdown source rendered by the demo.
const DOC: &str = "\
# Markdown widget demo

This paragraph is long enough to wrap across several rows at the widget's \
own width, re-flowing whenever the terminal is resized, breaking only at \
word boundaries rather than mid-word.

- Top-level bullet
  - Nested one level in, a different marker glyph
    - Nested twice, a third marker glyph
- Back to the top level

| Column | Value |
|---|---|
| alpha  | 10    |
| beta   | 250   |

```rust
fn main() {}
```

## See also

This project is open source; see [the quadraui repo](https://example.com/quadraui) for more.

The document keeps going after the table so scrolling all the way down \
reaches this very last line: END-OF-DOCUMENT.
";

/// Demo app owning a [`Markdown`].
pub struct MarkdownDemo {
    md: Markdown,
    /// Where the widget painted last frame, for `frame_tree` to register.
    area: Cell<Rect>,
    /// Every URL reported by a `UiEvent::RichTextLinkClicked`, in click
    /// order — a driver test's view into whether a click landed on the
    /// link.
    pub clicked_links: Vec<String>,
}

impl MarkdownDemo {
    pub fn new() -> Self {
        Self {
            md: Markdown::new(WidgetId::new("markdown:demo"), DOC),
            area: Cell::new(Rect::new(0.0, 0.0, 0.0, 0.0)),
            clicked_links: Vec::new(),
        }
    }
}

impl Default for MarkdownDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLogic for MarkdownDemo {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let vp = backend.viewport();
        let rect = Rect::new(0.0, 0.0, vp.width, vp.height);
        self.area.set(rect);
        let mut frame = ScreenLayout::new();
        frame.push(Surface::Widget {
            rect,
            widget: Box::new(self.md.clone()),
        });
        frame.draw(backend);
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        let mut tree = FrameTree::new();
        tree.push(self.md.id, self.area.get(), Box::new(self.md.clone()));
        tree
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        match event {
            UiEvent::TextDisplay(id, TextDisplayEvent::Scrolled { new_offset })
                if id == self.md.id =>
            {
                self.md.scroll_offset = new_offset;
                Reaction::Redraw
            }
            UiEvent::RichTextLinkClicked(id, url) if id == self.md.id => {
                self.clicked_links.push(url);
                Reaction::Continue
            }
            UiEvent::KeyPressed {
                key: Key::Char('q') | Key::Named(NamedKey::Escape),
                ..
            } => Reaction::Exit,
            UiEvent::WindowResized { .. } => Reaction::Redraw,
            _ => Reaction::Continue,
        }
    }
}
