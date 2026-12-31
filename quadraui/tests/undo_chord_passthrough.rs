#![cfg(feature = "tui")]
//! The undo/redo chord against every text-edit widget, driven through
//! `TuiDriver`'s real routing path.
//!
//! `EditIntent::from_key` reads Ctrl/Cmd+Z as undo and Ctrl/Cmd+Shift+Z as
//! redo. A widget only claims the chord when it has an edit to give back;
//! with nothing to undo or redo (an empty history, or a widget that keeps
//! no history at all) the key bubbles out as `UiEvent::KeyPressed`, so the
//! app's own Undo/Redo accelerator still fires. A widget that keeps a
//! history undoes and redoes a typed edit, and the chord does not bubble.

#[path = "common/one_widget.rs"]
mod one_widget;

use one_widget::{Apply, OneWidgetApp};
use quadraui::interactive::Interactive;
use quadraui::primitives::cell_grid::CellEditState;
use quadraui::tui::testing::TuiDriver;
use quadraui::{
    Cell, CellGrid, CellGridEvent, CommandLine, EmptyBody, FieldKind, FilePicker, FilePickerMode,
    FindReplaceField, FindReplacePanel, Form, FormEvent, FormField, InlineInput, Key, Modifiers,
    MsvAxis, MultiSectionView, MultiSectionViewEvent, Palette, PaletteEvent, PasswordInput,
    PathPickerAction, Rect, ScrollMode, Section, SectionAux, SectionBody, SectionHeader,
    SectionSize, SelectionMode, StyledText, TextArea, TextField, TextInput, TreeEvent, TreeRow,
    TreeRowEditState, TreeStyle, TreeView, UiEvent, WidgetId, FR_PANEL_WIDTH,
};

const COLS: u16 = 80;
const ROWS: u16 = 14;

fn ctrl() -> Modifiers {
    Modifiers {
        ctrl: true,
        ..Modifiers::default()
    }
}

fn cmd() -> Modifiers {
    Modifiers {
        cmd: true,
        ..Modifiers::default()
    }
}

fn shifted(mods: Modifiers) -> Modifiers {
    Modifiers {
        shift: true,
        ..mods
    }
}

/// How one widget is set up, focused and read back.
struct Case<W> {
    name: &'static str,
    widget: W,
    rect: Rect,
    apply: Apply<W>,
    /// The widget's current text, as the host last applied it.
    value: fn(&W) -> String,
    /// Text painted where a click focuses the widget's editor.
    focus_on: &'static str,
    /// Whether the widget keeps an undo history across events.
    history: bool,
}

/// Every `KeyPressed` the routing engine handed through to the app.
fn bubbled<W: Interactive + Clone + 'static>(driver: &TuiDriver<OneWidgetApp<W>>) -> usize {
    driver
        .app()
        .events
        .iter()
        .filter(|e| matches!(e, UiEvent::KeyPressed { .. }))
        .count()
}

/// Send `Z` (or shifted `Z`) with `mods`; returns whether it bubbled to
/// the app.
fn chord<W>(driver: &mut TuiDriver<OneWidgetApp<W>>, mods: Modifiers) -> bool
where
    W: Interactive + Clone + 'static,
{
    let before = bubbled(driver);
    let key = if mods.shift {
        Key::Char('Z')
    } else {
        Key::Char('z')
    };
    driver.dispatch(UiEvent::KeyPressed {
        key,
        modifiers: mods,
        repeat: false,
    });
    bubbled(driver) > before
}

fn check<W: Interactive + Clone + 'static>(case: Case<W>) {
    let Case {
        name,
        widget,
        rect,
        apply,
        value,
        focus_on,
        history,
    } = case;
    let mut driver = one_widget::driver(widget, rect, COLS, ROWS, apply);
    let (x, y) = driver
        .find(focus_on)
        .unwrap_or_else(|| panic!("{name}: {focus_on:?} painted:\n{}", driver.screen()));
    driver.click(x, y);
    let base = value(&driver.app().widget);

    for mods in [ctrl(), cmd()] {
        assert!(
            chord(&mut driver, mods),
            "{name}: undo with nothing to undo must reach the app ({mods:?})"
        );
        assert!(
            chord(&mut driver, shifted(mods)),
            "{name}: redo with nothing to redo must reach the app ({mods:?})"
        );
        assert_eq!(value(&driver.app().widget), base, "{name}");
    }

    driver.type_char('q');
    let typed = value(&driver.app().widget);
    assert_ne!(typed, base, "{name}: typing reaches the focused widget");

    if !history {
        for mods in [ctrl(), cmd()] {
            assert!(chord(&mut driver, mods), "{name}: no history to undo from");
            assert!(chord(&mut driver, shifted(mods)), "{name}");
        }
        assert_eq!(value(&driver.app().widget), typed, "{name}");
        return;
    }

    for mods in [ctrl(), cmd()] {
        assert!(!chord(&mut driver, mods), "{name}: undo is the widget's");
        assert_eq!(value(&driver.app().widget), base, "{name}: undone");
        assert!(
            !chord(&mut driver, shifted(mods)),
            "{name}: redo is the widget's"
        );
        assert_eq!(value(&driver.app().widget), typed, "{name}: redone");
    }
    assert!(!chord(&mut driver, ctrl()), "{name}");
    assert!(
        chord(&mut driver, ctrl()),
        "{name}: undo past the history's start reaches the app"
    );
    assert_eq!(value(&driver.app().widget), base, "{name}");
}

fn flat_changed(event: &UiEvent) -> Option<&str> {
    match event {
        UiEvent::Form(_, FormEvent::TextInputChanged { value, .. }) => Some(value),
        _ => None,
    }
}

#[test]
fn text_field() {
    fn apply(w: &mut TextField, e: &UiEvent) -> bool {
        flat_changed(e).is_some_and(|v| {
            w.value = v.to_string();
            w.cursor = Some(v.len());
            true
        })
    }
    check(Case {
        name: "TextField",
        widget: TextField::new(WidgetId::new("field")).with_value("abc"),
        rect: Rect::new(0.0, 0.0, 20.0, 1.0),
        apply,
        value: |w| w.value.clone(),
        focus_on: "abc",
        history: true,
    });
}

#[test]
fn text_area() {
    fn apply(w: &mut TextArea, e: &UiEvent) -> bool {
        flat_changed(e).is_some_and(|v| {
            w.value = v.to_string();
            w.cursor = Some(v.len());
            true
        })
    }
    let mut widget = TextArea::new(WidgetId::new("area"));
    widget.value = "abc".into();
    check(Case {
        name: "TextArea",
        widget,
        rect: Rect::new(0.0, 0.0, 20.0, 3.0),
        apply,
        value: |w| w.value.clone(),
        focus_on: "abc",
        history: true,
    });
}

#[test]
fn password_input() {
    fn apply(w: &mut PasswordInput, e: &UiEvent) -> bool {
        flat_changed(e).is_some_and(|v| {
            w.value = v.to_string();
            w.cursor = Some(v.len());
            true
        })
    }
    let mut widget = PasswordInput::new(WidgetId::new("pw"));
    widget.mask_char = '*';
    widget.value = "abc".into();
    check(Case {
        name: "PasswordInput",
        widget,
        rect: Rect::new(0.0, 0.0, 20.0, 1.0),
        apply,
        value: |w| w.value.clone(),
        focus_on: "***",
        history: true,
    });
}

#[test]
fn text_input() {
    fn apply(w: &mut TextInput, e: &UiEvent) -> bool {
        flat_changed(e).is_some_and(|v| {
            w.lines = v.split('\n').map(String::from).collect();
            let last = w.lines.len() - 1;
            w.cursor_line = last;
            w.cursor_col = w.lines[last].chars().count();
            true
        })
    }
    let mut widget = TextInput::new(WidgetId::new("input"));
    widget.lines = vec!["abc".into()];
    check(Case {
        name: "TextInput",
        widget,
        rect: Rect::new(0.0, 0.0, 20.0, 4.0),
        apply,
        value: |w| w.lines.join("\n"),
        focus_on: "abc",
        history: true,
    });
}

#[test]
fn command_line() {
    fn apply(w: &mut CommandLine, e: &UiEvent) -> bool {
        flat_changed(e).is_some_and(|v| {
            w.text = v.to_string();
            w.cursor_offset = Some(v.len());
            true
        })
    }
    check(Case {
        name: "CommandLine",
        widget: CommandLine {
            id: WidgetId::new("cmdline"),
            text: "abc".into(),
            cursor_offset: Some(3),
            right_align: false,
            selection: None,
        },
        rect: Rect::new(0.0, 0.0, COLS as f32, 1.0),
        apply,
        value: |w| w.text.clone(),
        focus_on: "abc",
        history: true,
    });
}

#[test]
fn palette_query() {
    fn apply(w: &mut Palette, e: &UiEvent) -> bool {
        match e {
            UiEvent::Palette(_, PaletteEvent::QueryChanged { value }) => {
                w.query = value.clone();
                w.query_cursor = value.len();
                true
            }
            _ => false,
        }
    }
    check(Case {
        name: "Palette",
        widget: Palette {
            id: WidgetId::new("palette"),
            title: "Commands".into(),
            query: "abc".into(),
            query_cursor: 3,
            has_focus: true,
            ..Palette::default()
        },
        rect: Rect::new(0.0, 0.0, 40.0, 8.0),
        apply,
        value: |w| w.query.clone(),
        focus_on: "abc",
        history: true,
    });
}

#[test]
fn file_picker_query() {
    fn apply(w: &mut FilePicker, e: &UiEvent) -> bool {
        match e {
            UiEvent::PathPicker(_, action) => {
                if !matches!(
                    action,
                    PathPickerAction::Confirmed { .. } | PathPickerAction::Cancelled
                ) {
                    w.apply(action, 10);
                }
                true
            }
            _ => false,
        }
    }
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("alpha.rs"), "").unwrap();
    check(Case {
        name: "FilePicker",
        widget: FilePicker::new(FilePickerMode::Open, dir.path(), Vec::new()),
        rect: Rect::new(0.0, 0.0, 60.0, 12.0),
        apply,
        value: |w| w.paths.query.clone(),
        focus_on: "alpha.rs",
        history: true,
    });
}

#[test]
fn form_text_row() {
    fn apply(w: &mut Form, e: &UiEvent) -> bool {
        match e {
            UiEvent::Form(_, FormEvent::FocusChanged { id }) => {
                w.focused_field = Some(*id);
                true
            }
            UiEvent::Form(_, FormEvent::TextInputChanged { id, value }) => {
                for f in w.fields.iter_mut().filter(|f| f.id == *id) {
                    if let FieldKind::TextInput { value: v, .. } = &mut f.kind {
                        *v = value.clone();
                    }
                }
                true
            }
            _ => false,
        }
    }
    let field = FormField {
        id: WidgetId::new("font"),
        label: StyledText::plain("Font"),
        kind: FieldKind::TextInput {
            value: "abc".into(),
            placeholder: String::new(),
            cursor: None,
            selection_anchor: None,
        },
        hint: StyledText::plain(""),
        disabled: false,
        validation: None,
        label_position: None,
        label_align: None,
        label_width: None,
        tab_index: None,
        control_width: None,
        min_control_width: None,
        row_align: None,
    };
    let form = Form {
        id: WidgetId::new("settings"),
        fields: vec![field],
        focused_field: None,
        scroll_offset: 0,
        has_focus: true,
        label_position: Default::default(),
        label_align: Default::default(),
        label_width: None,
        control_width: Default::default(),
        min_control_width: None,
        spacing: Default::default(),
    };
    check(Case {
        name: "Form",
        widget: form,
        rect: Rect::new(0.0, 0.0, 40.0, 4.0),
        apply,
        value: |w| match &w.fields[0].kind {
            FieldKind::TextInput { value, .. } => value.clone(),
            _ => unreachable!(),
        },
        focus_on: "abc",
        history: true,
    });
}

#[test]
fn find_replace_panel() {
    fn apply(w: &mut FindReplacePanel, e: &UiEvent) -> bool {
        match e {
            UiEvent::FindReplace(_, event) => {
                w.apply_event(event);
                true
            }
            _ => false,
        }
    }
    let mut panel = FindReplacePanel {
        id: WidgetId::new("editor:find"),
        query: "needle".into(),
        replacement: "pin".into(),
        show_replace: false,
        focus: FindReplaceField::Find.focus_index(),
        cursor: 6,
        sel_anchor: None,
        match_info: "1 of 3".into(),
        case_sensitive: false,
        whole_word: false,
        use_regex: false,
        preserve_case: false,
        in_selection: false,
        group_bounds: Rect::new(0.0, 0.0, COLS as f32, ROWS as f32),
        panel_width: FR_PANEL_WIDTH,
        replace_one_glyph: "R1".into(),
        replace_all_glyph: "R*".into(),
        hit_regions: Vec::new(),
        hidden_toggles: Vec::new(),
    };
    panel.rebuild_hit_regions();
    let rect = panel.anchored_rect_in(panel.group_bounds, &quadraui::Style::default(), 1.0, 1.0);
    check(Case {
        name: "FindReplacePanel",
        widget: panel,
        rect,
        apply,
        value: |w| w.query.clone(),
        focus_on: "needle",
        history: false,
    });
}

#[test]
fn cell_grid_in_cell_editor() {
    fn apply(w: &mut CellGrid, e: &UiEvent) -> bool {
        let UiEvent::CellGrid(_, event) = e else {
            return false;
        };
        w.has_focus = true;
        match event {
            CellGridEvent::Navigated {
                cursor,
                selection_anchor,
                row_scroll,
                col_scroll,
            } => {
                w.cursor = *cursor;
                w.selection_anchor = *selection_anchor;
                w.row_scroll = *row_scroll;
                w.col_scroll = *col_scroll;
            }
            CellGridEvent::CellEditStarted { edit, .. }
            | CellGridEvent::CellEditChanged { edit, .. } => w.editing = Some(edit.clone()),
            CellGridEvent::CellEditCommitted { .. } | CellGridEvent::CellEditCancelled { .. } => {
                w.editing = None
            }
            _ => {}
        }
        true
    }
    let mut grid = CellGrid::new(WidgetId::new("grid"));
    grid.row_count = 4;
    grid.col_count = 4;
    grid.default_col_width = 6.0;
    grid.cells = vec![vec![Cell::plain("abc")]];
    grid.editing = Some(CellEditState {
        text: "abc".into(),
        cursor: 3,
        selection_anchor: None,
        placeholder: None,
    });
    check(Case {
        name: "CellGrid",
        widget: grid,
        rect: Rect::new(0.0, 0.0, 40.0, 8.0),
        apply,
        value: |w| {
            w.editing
                .as_ref()
                .map(|e| e.text.clone())
                .unwrap_or_default()
        },
        focus_on: "abc",
        history: false,
    });
}

#[test]
fn tree_row_rename() {
    fn apply(w: &mut TreeView, e: &UiEvent) -> bool {
        match e {
            UiEvent::Tree(
                _,
                TreeEvent::RowRenameChanged {
                    text,
                    cursor,
                    selection_anchor,
                    ..
                },
            ) => {
                if let Some(edit) = w.rows[0].edit.as_mut() {
                    edit.text = text.clone();
                    edit.cursor = *cursor;
                    edit.selection_anchor = *selection_anchor;
                }
                true
            }
            _ => false,
        }
    }
    let path = vec![0];
    let tree = TreeView {
        id: WidgetId::new("tree"),
        rows: vec![TreeRow {
            path: path.clone(),
            indent: 0,
            icon: None,
            text: StyledText::plain("abc"),
            badge: None,
            is_expanded: None,
            decoration: Default::default(),
            edit: Some(TreeRowEditState {
                text: "abc".into(),
                cursor: 3,
                selection_anchor: None,
                placeholder: None,
            }),
            actions: Vec::new(),
        }],
        selection_mode: SelectionMode::Single,
        selected_path: Some(path),
        scroll_offset: 0,
        items_window: None,
        scroll_px: None,
        style: TreeStyle::default(),
        has_focus: true,
    };
    check(Case {
        name: "TreeView rename",
        widget: tree,
        rect: Rect::new(0.0, 0.0, 30.0, 4.0),
        apply,
        value: |w| {
            w.rows[0]
                .edit
                .as_ref()
                .map(|e| e.text.clone())
                .unwrap_or_default()
        },
        focus_on: "abc",
        history: false,
    });
}

#[test]
fn multi_section_view_search_input() {
    fn apply(w: &mut MultiSectionView, e: &UiEvent) -> bool {
        match e {
            UiEvent::MultiSectionView(
                _,
                MultiSectionViewEvent::AuxInputChanged {
                    section,
                    text,
                    caret,
                },
            ) => {
                if let Some(SectionAux::Search(input)) = &mut w.sections[*section].aux {
                    input.text = text.clone();
                    input.caret = *caret;
                    input.has_focus = true;
                }
                true
            }
            _ => false,
        }
    }
    let view = MultiSectionView {
        id: WidgetId::new("msv"),
        sections: vec![Section {
            id: "search".into(),
            header: SectionHeader {
                title: StyledText::plain("SEARCH"),
                ..Default::default()
            },
            body: SectionBody::Empty(EmptyBody {
                text: StyledText::plain("No results"),
                ..Default::default()
            }),
            aux: Some(SectionAux::Search(InlineInput {
                id: WidgetId::new("msv:query"),
                text: "abc".into(),
                caret: 3,
                placeholder: None,
                has_focus: false,
            })),
            size: SectionSize::EqualShare,
            collapsed: false,
            min_size: None,
            max_size: None,
        }],
        active_section: None,
        axis: MsvAxis::Vertical,
        allow_resize: true,
        allow_collapse: true,
        scroll_mode: ScrollMode::PerSection,
        has_focus: false,
        panel_scroll: 0.0,
    };
    check(Case {
        name: "MultiSectionView search input",
        widget: view,
        rect: Rect::new(0.0, 0.0, 30.0, 8.0),
        apply,
        value: |w| match &w.sections[0].aux {
            Some(SectionAux::Search(input)) => input.text.clone(),
            _ => unreachable!(),
        },
        focus_on: "abc",
        history: true,
    });
}
