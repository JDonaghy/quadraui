//! Merged single-widget TUI contract tests, half A of two
//! (the other half is `tui_widgets_b`).
//!
//! Every `widget_contract_*` file that tests exactly one widget's own
//! `Primitive`/`Interactive` contract on TUI becomes a `mod` here instead of
//! its own integration-test binary, so this tier is two rustc front-end jobs
//! instead of dozens on a 4-core Windows runner. Each test keeps its own
//! name, now reached as `tui_widgets_a::<file>::<test>`.

#[cfg(feature = "tui")]
#[path = "common/one_widget.rs"]
mod one_widget;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_activity_bar.rs"]
mod widget_contract_activity_bar;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_board.rs"]
mod widget_contract_board;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_breadcrumbs.rs"]
mod widget_contract_breadcrumbs;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_button.rs"]
mod widget_contract_button;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_canvas.rs"]
mod widget_contract_canvas;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_cell_grid.rs"]
mod widget_contract_cell_grid;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_cell_grid_editing.rs"]
mod widget_contract_cell_grid_editing;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_cell_grid_keymap_edit.rs"]
mod widget_contract_cell_grid_keymap_edit;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_chart.rs"]
mod widget_contract_chart;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_chat.rs"]
mod widget_contract_chat;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_checkbox.rs"]
mod widget_contract_checkbox;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_combo_box.rs"]
mod widget_contract_combo_box;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_command_center.rs"]
mod widget_contract_command_center;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_command_line.rs"]
mod widget_contract_command_line;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_completions.rs"]
mod widget_contract_completions;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_context_menu.rs"]
mod widget_contract_context_menu;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_data_table.rs"]
mod widget_contract_data_table;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_date_picker.rs"]
mod widget_contract_date_picker;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_dialog.rs"]
mod widget_contract_dialog;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_diff_view.rs"]
mod widget_contract_diff_view;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_drop_overlay.rs"]
mod widget_contract_drop_overlay;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_editor.rs"]
mod widget_contract_editor;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_editor_decorations.rs"]
mod widget_contract_editor_decorations;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_find_replace.rs"]
mod widget_contract_find_replace;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_float.rs"]
mod widget_contract_float;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_form.rs"]
mod widget_contract_form;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_icon_grid.rs"]
mod widget_contract_icon_grid;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_image.rs"]
mod widget_contract_image;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_markdown.rs"]
mod widget_contract_markdown;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_menu_bar.rs"]
mod widget_contract_menu_bar;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_menus_event_parity.rs"]
mod widget_contract_menus_event_parity;

#[cfg(feature = "tui")]
#[path = "tui_widgets_a/widget_contract_message_list.rs"]
mod widget_contract_message_list;
