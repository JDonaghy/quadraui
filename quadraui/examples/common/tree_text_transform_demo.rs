//! Backend-agnostic app code for the `text_transform` style token applied
//! to [`quadraui::TreeView`] row labels ([`tui_tree_text_transform`]) —
//! confirms [`quadraui::Style::text_transform`] reaches a `TreeView`'s row
//! text the same way [`text_transform_demo::TextTransformDemo`] already
//! proved it reaches `Button`'s label, now mapped over a
//! [`quadraui::StyledText`]'s spans instead of a plain `String` (see
//! [`quadraui::primitives::tree::paint_cells`]'s own doc for why
//! `TreeRow::text` needs that per-span mapping).
//!
//! Two identical two-row trees, one above the other: the top paints with
//! no override at all, the bottom with
//! [`quadraui::TextTransform::Uppercase`] pushed around its paint — so the
//! only visible difference between them is this one token, not different
//! row labels.
//!
//! TUI-only (see `CLAUDE.md`'s "One backend per issue"); GTK/macOS/Win
//! parity is explicitly out of scope here — `TreeView`'s own
//! `native_surface_paint::paint_with_scroll_px` applies
//! [`quadraui::Style::text_transform`] from the identical `Style` this
//! demo pushes, so no further per-backend work is needed to extend it
//! there.
//!
//! Controls:
//! - q / Esc    quit

use quadraui::{
    AppLogic, Backend, Decoration, DrawsPrimitives, Key, NamedKey, Reaction, Rect, SelectionMode,
    StyleOverride, StyledText, TextTransform, TreeRow, TreeStyle, TreeView, UiEvent, WidgetId,
};

/// Shared by both trees — the only thing that varies between them is the
/// pushed `text_transform` override, not these labels.
const LABELS: [&str; 2] = ["save draft", "load file"];

fn tree(id: &'static str) -> TreeView {
    TreeView {
        id: WidgetId::new(id),
        rows: LABELS
            .iter()
            .enumerate()
            .map(|(index, label)| TreeRow {
                path: vec![index as u16],
                indent: 0,
                text: StyledText::plain(*label),
                icon: None,
                badge: None,
                is_expanded: None,
                decoration: Decoration::Normal,
                edit: None,
                actions: Vec::new(),
            })
            .collect(),
        selection_mode: SelectionMode::default(),
        selected_path: None,
        scroll_offset: 0,
        items_window: None,
        scroll_px: None,
        has_focus: false,
        style: TreeStyle::default(),
    }
}

pub struct TreeTextTransformDemo {
    plain: TreeView,
    upper: TreeView,
    last_message: String,
}

impl TreeTextTransformDemo {
    pub fn new() -> Self {
        Self {
            plain: tree("tree-text-transform:plain"),
            upper: tree("tree-text-transform:upper"),
            last_message: "q=quit".into(),
        }
    }

    /// The body, split into an upper (plain) and lower (uppercase) half —
    /// same floor-then-remainder split
    /// [`quadraui::compose::message_dialog`]'s own two-band layouts use,
    /// so the halves never overlap by a stray rounding pixel.
    fn body_rects(backend: &dyn Backend) -> (Rect, Rect) {
        let vp = backend.viewport();
        let lh = backend.line_height();
        let body_h = (vp.height - lh).max(0.0);
        let top_h = (body_h / 2.0).floor();
        (
            Rect::new(0.0, 0.0, vp.width, top_h),
            Rect::new(0.0, top_h, vp.width, body_h - top_h),
        )
    }

    fn status_bar(&self) -> quadraui::StatusBar {
        use quadraui::{Color, StatusBarSegment};
        quadraui::StatusBar {
            id: WidgetId::new("tree-text-transform:status"),
            left_segments: vec![StatusBarSegment {
                text: format!("  {} ", self.last_message),
                fg: Color::rgb(255, 255, 255),
                bg: Color::rgb(40, 80, 120),
                bold: false,
                action_id: None,
            }],
            right_segments: vec![StatusBarSegment {
                text: " q=quit ".into(),
                fg: Color::rgb(200, 200, 200),
                bg: Color::rgb(40, 80, 120),
                bold: false,
                action_id: None,
            }],
        }
    }
}

impl Default for TreeTextTransformDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLogic for TreeTextTransformDemo {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let vp = backend.viewport();
        let lh = backend.line_height();
        let status_rect = Rect::new(0.0, vp.height - lh, vp.width, lh);
        let _ = backend.draw_dyn(status_rect, &self.status_bar(), &());

        let (top, bottom) = Self::body_rects(backend);
        let _ = backend.draw_dyn(top, &self.plain, &());

        let over = StyleOverride::new().text_transform(TextTransform::Uppercase);
        let _ =
            quadraui::with_scoped_style(backend, &over, |b| b.draw_dyn(bottom, &self.upper, &()));
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        match event {
            UiEvent::KeyPressed {
                key: Key::Char('q') | Key::Named(NamedKey::Escape),
                ..
            } => Reaction::Exit,
            UiEvent::WindowResized { .. } => Reaction::Redraw,
            _ => Reaction::Continue,
        }
    }
}
