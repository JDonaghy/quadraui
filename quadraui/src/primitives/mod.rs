//! Widget primitives.
//!
//! Each primitive module exports a declarative data struct describing the
//! widget, layout/hit-test types, and any supporting types. Backends
//! implement rendering and input handling against these types. A handful
//! of primitives also carry a companion `*Event` enum that either bubbles
//! through [`crate::UiEvent`] (e.g. `TreeEvent`, `FormEvent`) or is
//! app-constructed from the primitive's own hit-test result (e.g.
//! `PaletteEvent`) — most primitives resolve interaction purely through
//! their `*Hit` type instead.

pub mod activity_bar;
pub mod board;
pub mod breadcrumbs;
pub mod button;
pub mod canvas;
pub mod cell_grid;
pub mod chart;
pub mod checkbox;
pub mod combo_box;
pub mod command_center;
pub mod command_line;
pub mod completions;
pub mod container;
pub mod context_menu;
pub mod data_table;
pub mod date_picker;
pub mod dialog;
pub mod diff_view;
pub mod drop_zone;
pub mod editor;
pub mod find_replace;
pub mod float;
pub mod form;
pub mod icon_grid;
pub mod image;
pub mod layout_metrics;
pub mod list;
pub mod markdown;
pub mod menu_bar;
pub mod message_list;
pub mod minimap;
pub mod multi_section_view;
pub mod number_input;
pub mod palette;
pub mod password_input;
pub mod pipeline_view;
pub mod progress;
pub mod radio_group;
pub mod rich_text_popup;
pub mod row_stack;
pub mod scroll_view;
pub mod scrollbar;
pub mod select;
pub mod sidebar_panel;
pub mod slider;
pub mod spinner;
pub mod split;
pub mod split_tree;
pub mod status_bar;
pub mod switch;
pub mod tab_bar;
pub mod terminal;
pub mod text_area;
pub mod text_display;
pub mod text_field;
pub mod text_input;
pub mod toast;
pub mod toolbar;
pub mod tooltip;
pub mod tree;
pub mod tree_table;
