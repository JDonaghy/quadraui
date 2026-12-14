//! The demo registry — the one list port issues append a line to.
//!
//! Each entry is a constructor for one boxed [`crate::Demo`]. The gallery
//! shell (`crate::app::GalleryApp`) only ever iterates this list; it has
//! no per-demo knowledge beyond what `Demo` exposes, so adding a demo is
//! exactly one line here plus the demo's own module — no shell code
//! changes.

use crate::demos::activity_bar::ActivityBarDemo;
use crate::demos::board::BoardDemo;
use crate::demos::bottom_panel::BottomPanelDemo;
use crate::demos::breadcrumbs::BreadcrumbsDemo;
use crate::demos::canvas::CanvasDemo;
use crate::demos::caret_shape::CaretShapeDemo;
use crate::demos::cell_grid::CellGridDemo;
use crate::demos::chart::ChartDemo;
use crate::demos::chat::ChatDemo;
use crate::demos::checkbox::CheckboxDemo;
use crate::demos::clipboard::ClipboardDemo;
use crate::demos::combo_box::ComboBoxDemo;
use crate::demos::command_center::CommandCenterDemo;
use crate::demos::command_line::CommandLineDemo;
use crate::demos::completions::CompletionsDemo;
use crate::demos::context_menu::ContextMenuDemo;
use crate::demos::data_table::DataTableDemo;
use crate::demos::dialog::DialogDemo;
use crate::demos::diff_view::DiffViewDemo;
use crate::demos::drop_zone::DropZoneDemo;
use crate::demos::editor::EditorDemo;
use crate::demos::file_dialog::FileDialogDemo;
use crate::demos::file_picker::FilePickerDemo;
use crate::demos::find_replace::FindReplaceDemo;
use crate::demos::float::FloatDemo;
use crate::demos::focus::FocusDemo;
use crate::demos::form::FormDemo;
use crate::demos::help_overlay::HelpOverlayDemo;
use crate::demos::icon_grid::IconGridDemo;
use crate::demos::image::ImageDemo;
use crate::demos::indicators::IndicatorsDemo;
use crate::demos::markdown::MarkdownDemo;
use crate::demos::menu_bar::MenuBarDemo;
use crate::demos::message_dialog::MessageDialogDemo;
use crate::demos::message_list::MessageListDemo;
use crate::demos::minimap::MinimapDemo;
use crate::demos::number_input::NumberInputDemo;
use crate::demos::palette::PaletteDemo;
use crate::demos::pipeline::PipelineDemo;
use crate::demos::radio_group::RadioGroupDemo;
use crate::demos::scroll_view::ScrollViewDemo;
use crate::demos::search_panel::SearchPanelDemo;
use crate::demos::sidebar::SidebarDemo;
use crate::demos::split::SplitDemo;
use crate::demos::status_bar::StatusBarDemo;
use crate::demos::tab_bar::TabBarDemo;
#[cfg(feature = "terminal")]
use crate::demos::terminal::TerminalDemo;
use crate::demos::text_display::TextDisplayDemo;
use crate::demos::text_field::TextFieldDemo;
use crate::demos::text_input::TextInputDemo;
use crate::demos::text_selection::TextSelectionDemo;
use crate::demos::toast::ToastDemo;
use crate::demos::toolbar::ToolbarDemo;
use crate::demos::tooltip::TooltipDemo;
use crate::demos::tree::TreeDemo;
use crate::demos::tree_table::TreeTableDemo;
use crate::demos::window_control::WindowControlDemo;
use crate::demos::workspace::WorkspaceDemo;
use crate::Demo;

/// Construct every registered demo, in registration order.
///
/// Port issues append one `Box::new(...)` line to this `vec!` — nothing
/// else in the gallery needs to change. The registry-driven test in
/// `tests/gallery_driver.rs` exercises every entry this returns, so a
/// newly-appended demo gets smoke coverage for free.
pub fn registry() -> Vec<Box<dyn Demo>> {
    #[allow(unused_mut)]
    let mut demos: Vec<Box<dyn Demo>> = vec![
        Box::new(ToastDemo::new()),
        // Overlays, feedback & platform.
        Box::new(TooltipDemo::new()),
        Box::new(DialogDemo::new()),
        Box::new(MessageDialogDemo::new()),
        Box::new(HelpOverlayDemo::new()),
        Box::new(ContextMenuDemo::new()),
        Box::new(ClipboardDemo::new()),
        Box::new(FileDialogDemo::new()),
        Box::new(CompletionsDemo::new()),
        // Layout & chrome.
        Box::new(ActivityBarDemo::new()),
        Box::new(MenuBarDemo::new()),
        Box::new(ToolbarDemo::new()),
        Box::new(StatusBarDemo::new()),
        Box::new(TabBarDemo::new()),
        Box::new(BreadcrumbsDemo::new()),
        Box::new(BottomPanelDemo::new()),
        Box::new(SidebarDemo::new()),
        Box::new(SplitDemo::new()),
        Box::new(FloatDemo::new()),
        Box::new(WindowControlDemo::new()),
        Box::new(WorkspaceDemo::new()),
        Box::new(CommandCenterDemo::new()),
        Box::new(ScrollViewDemo::new()),
        Box::new(DropZoneDemo::new()),
        // Input & forms.
        Box::new(TextInputDemo::new()),
        Box::new(TextFieldDemo::new()),
        Box::new(FormDemo::new()),
        Box::new(CaretShapeDemo::new()),
        Box::new(CommandLineDemo::new()),
        Box::new(TextSelectionDemo::new()),
        Box::new(FindReplaceDemo::new()),
        Box::new(FocusDemo::new()),
        Box::new(PaletteDemo::new()),
        Box::new(FilePickerDemo::new()),
        Box::new(CheckboxDemo::new()),
        Box::new(ComboBoxDemo::new()),
        Box::new(RadioGroupDemo::new()),
        Box::new(NumberInputDemo::new()),
        // Text & content.
        Box::new(MarkdownDemo::new()),
        Box::new(TextDisplayDemo::new()),
        Box::new(EditorDemo::new()),
        Box::new(ChatDemo::new()),
        // Data views.
        Box::new(DataTableDemo::new()),
        Box::new(CellGridDemo::new()),
        Box::new(TreeDemo::new()),
        Box::new(TreeTableDemo::new()),
        Box::new(ChartDemo::new()),
        Box::new(BoardDemo::new()),
        Box::new(PipelineDemo::new()),
        Box::new(DiffViewDemo::new()),
        Box::new(MinimapDemo::new()),
        Box::new(IndicatorsDemo::new()),
        Box::new(CanvasDemo::new()),
        Box::new(ImageDemo::new()),
        Box::new(SearchPanelDemo::new()),
        Box::new(MessageListDemo::new()),
        Box::new(IconGridDemo::new()),
    ];
    // Spawns a real PTY (quadraui::terminal_engine) — only registered
    // when the `terminal` feature is enabled, so a plain `tui`/`gtk`
    // gallery build never tries to spawn a shell it has no feature
    // support for.
    #[cfg(feature = "terminal")]
    demos.push(Box::new(TerminalDemo::new()));
    demos
}
