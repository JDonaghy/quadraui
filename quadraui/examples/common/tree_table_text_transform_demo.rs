//! Backend-agnostic app code for the `text_transform` style token applied
//! to a [`quadraui::TreeTable`]'s column 0 ("tree cell") label
//! ([`tui_tree_table_text_transform`]) — `TreeTable` wraps a
//! [`quadraui::DataTable`] and paints its own tree cell through the same
//! `paint_cell`/`draw_cell` [`data_table_text_transform_demo`] already
//! exercises, but via a structurally distinct call path (indent/chevron
//! prefix via `paint_tree_cell`, then an offset cell paint) — this demo
//! proves that path specifically, rather than assuming it from
//! `DataTable`'s own proof.
//!
//! Two identical two-row trees, one above the other: the top paints with
//! no override at all, the bottom with
//! [`quadraui::TextTransform::Uppercase`] pushed around its paint — so
//! the only visible difference between them is this one token, not
//! different labels.
//!
//! TUI-only (see `CLAUDE.md`'s "One backend per issue"); GTK/macOS/Win
//! parity is explicitly out of scope here.
//!
//! Controls:
//! - q / Esc    quit

use quadraui::{
    AppLogic, Backend, Column, ColumnAlign, ColumnWidth, DataRow, DataTable, DrawsPrimitives, Key,
    NamedKey, Reaction, Rect, SelectionMode, StyleOverride, StyledText, TextTransform, TreeTable,
    TreeTableNode, UiEvent, WidgetId,
};

/// Shared by both trees — the only thing that varies between them is the
/// pushed `text_transform` override, not this label.
const LABELS: [&str; 2] = ["save draft", "load file"];

fn tree_table(id: &'static str) -> TreeTable {
    let table = DataTable {
        selection_mode: SelectionMode::default(),
        selected_indices: Vec::new(),
        id: WidgetId::new(id),
        columns: vec![Column {
            detail: None,
            title: "name".into(),
            width: ColumnWidth::Flex(1.0),
            align: ColumnAlign::Left,
        }],
        rows: LABELS
            .iter()
            .map(|label| DataRow {
                cells: vec![StyledText::plain(*label)],
                decoration: Default::default(),
            })
            .collect(),
        selected_idx: None,
        scroll_offset: 0,
        items_window: None,
        scroll_px: None,
        sort: None,
        has_focus: false,
        show_scrollbar: false,
        min_total_width: None,
        h_scroll: 0.0,
        column_overrides: Vec::new(),
        footer: None,
        bordered: false,
        striped: false,
        glyphs: None,
        row_height: None,
        cell_padding_x: None,
        editing: None,
    };
    let tree = (0..LABELS.len())
        .map(|index| TreeTableNode::new(vec![index as u16], 0))
        .collect();
    TreeTable::new(table, tree)
}

pub struct TreeTableTextTransformDemo {
    plain: TreeTable,
    upper: TreeTable,
    last_message: String,
}

impl TreeTableTextTransformDemo {
    pub fn new() -> Self {
        Self {
            plain: tree_table("tree-table-text-transform:plain"),
            upper: tree_table("tree-table-text-transform:upper"),
            last_message: "q=quit".into(),
        }
    }

    /// The body, split into an upper (plain) and lower (uppercase) half —
    /// same floor-then-remainder split
    /// [`super::data_table_text_transform_demo::DataTableTextTransformDemo::body_rects`]
    /// uses, so the halves never overlap by a stray rounding pixel.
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
            id: WidgetId::new("tree-table-text-transform:status"),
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

impl Default for TreeTableTextTransformDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLogic for TreeTableTextTransformDemo {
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
