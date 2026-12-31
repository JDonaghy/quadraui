//! `DataTable` inline cell edit demo ([`tui_data_table_editing`]).
//!
//! A small roster table where F2 at the keyboard cursor, or a
//! double-click on a cell, starts editing it; typing edits the buffer,
//! Enter/Tab commit it into the table's own rows, and Escape cancels —
//! the same `CellEditState` request/start/change/commit/cancel
//! vocabulary `DataTable` shares with `CellGrid`'s own inline editor.
//!
//! Keys:
//! - ↑ / ↓ or a click — select a row
//! - ← / → — move the keyboard's column cursor
//! - F2 — start editing the cursor cell, seeded with its current text
//! - a double-click — start editing the clicked cell, seeded with its
//!   current text and the caret under the pointer
//! - Enter / Tab — commit the edit
//! - Escape — cancel an edit in progress, or quit with none active
//! - q — quit (ignored while an edit is in progress, the same way any
//!   other plain character would be)
//!
//! Driven entirely through [`AppLogic::frame_tree`]: `DataTable` paints
//! and routes itself exactly as any other widget-contract primitive —
//! this demo has no hand-rolled hit-testing of its own.

use std::cell::Cell as StdCell;

use quadraui::primitives::cell_grid::CellEditState;
use quadraui::DrawsPrimitives;
use quadraui::{
    AppLogic, Backend, Column, ColumnAlign, ColumnWidth, DataRow, DataTable, DataTableEvent,
    FrameTree, Reaction, Rect, ScreenLayout, StatusBar, StatusBarSegment, StyledText, Surface,
    UiEvent, WidgetId,
};

fn column(title: &str) -> Column {
    Column {
        detail: None,
        title: title.to_string(),
        width: ColumnWidth::Flex(1.0),
        align: ColumnAlign::Left,
    }
}

fn row(name: &str, role: &str) -> DataRow {
    DataRow {
        cells: vec![StyledText::plain(name), StyledText::plain(role)],
        decoration: Default::default(),
    }
}

pub struct DataTableEditingApp {
    id: WidgetId,
    table: DataTable,
    last_message: String,
    /// The table's rect from the last `render`, read back by `frame_tree`
    /// (which has no `Backend` of its own to measure a viewport with) —
    /// the same cached-rect convention `SwitchStyleDemo::switch_rects`
    /// follows.
    table_rect: StdCell<Rect>,
}

impl DataTableEditingApp {
    pub fn new() -> Self {
        let id = WidgetId::new("demo:data-table-editing");
        let table = DataTable {
            selection_mode: Default::default(),
            selected_indices: Vec::new(),
            id,
            columns: vec![column("Name"), column("Role")],
            rows: vec![
                row("Ada Lovelace", "Mathematician"),
                row("Grace Hopper", "Rear Admiral"),
                row("Alan Turing", "Cryptanalyst"),
                row("Margaret Hamilton", "Software Engineer"),
            ],
            selected_idx: Some(0),
            scroll_offset: 0,
            items_window: None,
            scroll_px: None,
            sort: None,
            has_focus: true,
            show_scrollbar: false,
            min_total_width: None,
            h_scroll: 0.0,
            column_overrides: vec![],
            footer: None,
            bordered: false,
            striped: true,
            glyphs: None,
            row_height: None,
            cell_padding_x: None,
            editing: None,
        };
        Self {
            id,
            table,
            last_message: "↑↓ select · ←→ column · F2/double-click edit · q quit".into(),
            table_rect: StdCell::new(Rect::new(0.0, 0.0, 0.0, 0.0)),
        }
    }

    /// The plain text at `(row, col)` — the seed a `CellEditRequested`
    /// answer uses, since this demo owns the table's rows directly and
    /// has no separate backing store to round-trip through.
    fn cell_text(&self, row: usize, col: usize) -> String {
        self.table.rows[row].cells[col]
            .spans
            .iter()
            .map(|s| s.text.as_str())
            .collect()
    }

    fn status_bar(&self) -> StatusBar {
        use quadraui::Color;
        StatusBar {
            id: WidgetId::new("demo:data-table-editing:status"),
            left_segments: vec![StatusBarSegment {
                text: format!("  {}  ", self.last_message),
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

impl Default for DataTableEditingApp {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLogic for DataTableEditingApp {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let vp = backend.viewport();
        let lh = backend.line_height();
        let bar_h = if lh > 1.5 { lh * 1.5 } else { lh };
        let table_rect = Rect::new(0.0, 0.0, vp.width, vp.height - bar_h);
        self.table_rect.set(table_rect);

        let mut frame = ScreenLayout::new();
        frame.push(Surface::Widget {
            rect: table_rect,
            widget: Box::new(self.table.clone()),
        });
        frame.draw(backend);

        let bar_rect = Rect::new(0.0, vp.height - bar_h, vp.width, bar_h);
        let _ = backend.draw_dyn(bar_rect, &self.status_bar(), &());
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        let mut tree = FrameTree::new();
        tree.push(self.id, self.table_rect.get(), Box::new(self.table.clone()));
        tree
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        let UiEvent::DataTable(id, ev) = &event else {
            return Reaction::Continue;
        };
        if *id != self.id {
            return Reaction::Continue;
        }
        match ev {
            DataTableEvent::RowSelected { idx } => {
                self.table.selected_idx = Some(*idx);
            }
            DataTableEvent::CellEditRequested { row, col } => {
                self.table.editing = Some(Box::new(CellEditState {
                    text: self.cell_text(*row, *col),
                    cursor: 0,
                    selection_anchor: None,
                    placeholder: None,
                }));
                self.last_message = "editing — Enter/Tab commit, Esc cancels".into();
            }
            DataTableEvent::CellEditStarted { edit, .. } => {
                self.table.editing = Some(Box::new(edit.clone()));
                self.last_message = "editing — Enter/Tab commit, Esc cancels".into();
            }
            DataTableEvent::CellEditChanged { edit, .. } => {
                self.table.editing = Some(Box::new(edit.clone()));
            }
            DataTableEvent::CellEditCommitted { row, col, text } => {
                self.table.rows[*row].cells[*col] = StyledText::plain(text.clone());
                self.table.editing = None;
                self.last_message = format!("committed: {text}");
            }
            DataTableEvent::CellEditCancelled { .. } => {
                self.table.editing = None;
                self.last_message = "cancelled".into();
            }
            DataTableEvent::KeyPressed { key, .. } if key == "q" || key == "Escape" => {
                return Reaction::Exit;
            }
            _ => return Reaction::Continue,
        }
        Reaction::Redraw
    }
}
