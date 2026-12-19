//! Merged single-widget TUI contract tests, half B of two
//! (the other half is `tui_widgets_a`).
//!
//! Every `widget_contract_*` file that tests exactly one widget's own
//! `Primitive`/`Interactive` contract on TUI becomes a `mod` here instead of
//! its own integration-test binary, so this tier is two rustc front-end jobs
//! instead of dozens on a 4-core Windows runner. Each test keeps its own
//! name, now reached as `tui_widgets_b::<file>::<test>`.

#[cfg(feature = "tui")]
#[path = "common/one_widget.rs"]
mod one_widget;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_minimap.rs"]
mod widget_contract_minimap;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_multi_section_view.rs"]
mod widget_contract_multi_section_view;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_number_input.rs"]
mod widget_contract_number_input;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_palette.rs"]
mod widget_contract_palette;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_password_input.rs"]
mod widget_contract_password_input;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_pipeline_view.rs"]
mod widget_contract_pipeline_view;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_progress.rs"]
mod widget_contract_progress;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_radio_group.rs"]
mod widget_contract_radio_group;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_rich_text_popup.rs"]
mod widget_contract_rich_text_popup;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_scroll_view.rs"]
mod widget_contract_scroll_view;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_scrollbar.rs"]
mod widget_contract_scrollbar;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_select.rs"]
mod widget_contract_select;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_sidebar.rs"]
mod widget_contract_sidebar;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_sidebar_panel.rs"]
mod widget_contract_sidebar_panel;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_slider.rs"]
mod widget_contract_slider;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_spinner.rs"]
mod widget_contract_spinner;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_split.rs"]
mod widget_contract_split;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_split_tree.rs"]
mod widget_contract_split_tree;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_status_bar.rs"]
mod widget_contract_status_bar;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_switch.rs"]
mod widget_contract_switch;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_tab_group.rs"]
mod widget_contract_tab_group;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_terminal.rs"]
mod widget_contract_terminal;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_text_area.rs"]
mod widget_contract_text_area;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_text_display.rs"]
mod widget_contract_text_display;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_text_field.rs"]
mod widget_contract_text_field;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_text_input.rs"]
mod widget_contract_text_input;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_toast.rs"]
mod widget_contract_toast;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_toolbar.rs"]
mod widget_contract_toolbar;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_tooltip.rs"]
mod widget_contract_tooltip;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_tree_table.rs"]
mod widget_contract_tree_table;

#[cfg(feature = "tui")]
#[path = "tui_widgets_b/widget_contract_with_font_role.rs"]
mod widget_contract_with_font_role;
