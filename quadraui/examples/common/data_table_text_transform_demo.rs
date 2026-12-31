//! Backend-agnostic app code for the `text_transform` style token applied
//! to a [`quadraui::DataTable`]'s column headers and cells
//! ([`tui_data_table_text_transform`]) — confirms
//! [`quadraui::Style::text_transform`] reaches both `Column::title` (a
//! plain `String`, same shape as `Button::label`) and a cell's
//! [`quadraui::StyledText`] spans (the same per-span mapping
//! [`tree_text_transform_demo`] already proved for `TreeRow::text`) the
//! same way [`text_transform_demo::TextTransformDemo`] proved it reaches
//! `Button`.
//!
//! Two identical two-column, two-row tables, one above the other: the
//! top paints with no override at all, the bottom with
//! [`quadraui::TextTransform::Uppercase`] pushed around its paint — so
//! the only visible difference between them is this one token, not
//! different headers or cell text. `TreeTable` wraps `DataTable` but
//! routes its own column 0 through an indent/chevron prefix before
//! reaching the same `paint_cell`/`draw_cell` — a structurally distinct
//! path this demo does not exercise, so it has its own demo
//! (`tree_table_text_transform_demo`) rather than being assumed covered.
//!
//! TUI-only (see `CLAUDE.md`'s "One backend per issue"); GTK/macOS/Win
//! parity is explicitly out of scope here — `DataTable`'s own
//! `native_surface_paint::paint_with_layout` applies
//! [`quadraui::Style::text_transform`] from the identical `Style` this
//! demo pushes, so no further per-backend work is needed to extend it
//! there.
//!
//! Controls:
//! - q / Esc    quit

use quadraui::{
    AppLogic, Backend, Column, ColumnAlign, ColumnWidth, DataRow, DataTable, DrawsPrimitives, Key,
    NamedKey, Reaction, Rect, SelectionMode, StyleOverride, StyledText, TextTransform, UiEvent,
    WidgetId,
};

fn table(id: &'static str) -> DataTable {
    DataTable {
        selection_mode: SelectionMode::default(),
        selected_indices: Vec::new(),
        id: WidgetId::new(id),
        columns: vec![
            Column {
                detail: None,
                title: "name".into(),
                width: ColumnWidth::Flex(1.0),
                align: ColumnAlign::Left,
            },
            Column {
                detail: None,
                title: "status".into(),
                width: ColumnWidth::Flex(1.0),
                align: ColumnAlign::Left,
            },
        ],
        rows: vec![
            DataRow {
                cells: vec![StyledText::plain("pod-a"), StyledText::plain("running")],
                decoration: Default::default(),
            },
            DataRow {
                cells: vec![StyledText::plain("pod-b"), StyledText::plain("pending")],
                decoration: Default::default(),
            },
        ],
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
    }
}

pub struct DataTableTextTransformDemo {
    plain: DataTable,
    upper: DataTable,
    last_message: String,
}

impl DataTableTextTransformDemo {
    pub fn new() -> Self {
        Self {
            plain: table("data-table-text-transform:plain"),
            upper: table("data-table-text-transform:upper"),
            last_message: "q=quit".into(),
        }
    }

    /// The body, split into an upper (plain) and lower (uppercase) half —
    /// same floor-then-remainder split
    /// [`tree_text_transform_demo::TreeTextTransformDemo::body_rects`]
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
            id: WidgetId::new("data-table-text-transform:status"),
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

impl Default for DataTableTextTransformDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLogic for DataTableTextTransformDemo {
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
