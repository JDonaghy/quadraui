//! GTK font-role conformance scenario (`crate::font_role`'s module doc,
//! `quadraui/src/font_role.rs`, has the full policy account) — the GTK
//! twin of `tests/macos_font_role.rs`.
//!
//! On GTK, `GtkBackend`'s own `PaintSurface` implementation is the
//! default surface every non-editor-class primitive paints through —
//! Form, Palette, TextInput, Completions and Toast among them.
//! This file paints each of those five primitives twice, with the
//! chrome/editor font sizes swapped between runs, and asserts the
//! painted text run tracks the chrome font's size every time, proving
//! the primitive paints in [`quadraui::FontRole::Chrome`] regardless of
//! what the editor font is set to. `DataTable` is chrome too but is
//! deliberately absent from this file — see the comment next to where
//! its test would have gone, just above `draw_form_paints_in_chrome_font`
//! below.
//!
//! `Spinner`, `Tooltip` and `MessageList` paint through a
//! different seam — each has its own `(cr, pango_layout)` call site in
//! `GtkBackend` rather than going through `PaintSurface` — but the same
//! chrome-by-default policy applies to all four (none is editor-class),
//! so `draw_spinner_paints_in_chrome_font`,
//! `draw_tooltip_paints_in_chrome_font`,
//! `draw_settings_chrome_paints_in_chrome_font` and
//! `draw_message_list_paints_in_chrome_font` cover them with the same
//! paired-run probe.
//!
//! It also covers the opposite direction for every
//! `EditorClassPrimitive` with a GTK call site that paints through
//! `GtkBackend`'s own `PaintSurface` impl: `Terminal` and `DiffView`
//! always paint through `EditorSurface` (the dedicated adapter that
//! opts them back into the editor font), so
//! `terminal_paints_in_editor_font` and
//! `draw_diff_view_paints_in_editor_font` run the same paired-run probe
//! with the assertion flipped, proving each call site tracks the
//! *editor* font's size regardless of what chrome is set to.
//!
//! `TextDisplay` is the one exception: its `EditorSurface` opt-in is
//! conditional on `TextDisplay::monospace`, not unconditional, so it gets
//! *two* scenarios instead of one —
//! `draw_text_display_paints_in_chrome_font_by_default` (the common
//! case: a plain display is prose) alongside
//! `draw_text_display_paints_in_editor_font_when_monospace` (the opt-in).
//!
//! `Terminal`'s probe looks for a one-character needle, not [`LABEL`]:
//! `primitives::terminal::paint` emits one text run per grid cell, so
//! the widest run it can produce is a single glyph.
//!
//! Reads painted runs through
//! [`quadraui::gtk::testing::GtkDriver::find_bounds`], backed by
//! `GtkBackend::painted_text` — recorded at the
//! `gtk::painted_text::show_layout` choke point every GTK rasteriser
//! paints through, so a run's width is a direct readout of the font
//! that shaped it, immune to the background fill / border stroke /
//! filled track every one of these primitives also paints (see
//! `tests/macos_font_role.rs`'s module doc, "Why painted-run width, and
//! not an ink-pixel count", for the fuller account of why a pixel probe
//! is the wrong oracle for a whole primitive).
//!
//! Scoped to the `gtk` feature only, matching `src/gtk/backend.rs`'s own
//! scope. A primitive is intentionally absent from this file if it is
//! unconditionally editor-class (paints in the editor font on purpose —
//! `crate::font_role::EditorClassPrimitive::ALL`, minus `TextDisplay`'s
//! conditional case above) or if it paints no text of its own (`Split`,
//! `SplitTree`, `Scrollbar`).

#![cfg(feature = "gtk")]

use quadraui::gtk::testing::GtkDriver;
use quadraui::DrawsPrimitives;
use quadraui::{
    AppLogic, Backend, Color, CompletionItem, CompletionItemMeasure, CompletionKind, Completions,
    Decoration, DiffEditability, DiffHunk, DiffMode, DiffPane, DiffRow, DiffRowKind, DiffView,
    FieldKind, Form, FormField, MessageList, MessageRow, Palette, PaletteItem, Reaction, Rect,
    Spinner, StyledSpan, StyledText, Terminal, TerminalCell, TerminalCursorShape, TextDisplay,
    TextDisplayLine, TextInput, Toast, ToastCorner, ToastOverlay, ToastSeverity, Tooltip,
    TooltipMeasure, UiEvent, WidgetId,
};

const W: i32 = 640;
const H: i32 = 400;

/// The label text every primitive under test paints. Deliberately a
/// string no primitive's own chrome (title, placeholder, `×` affordance)
/// can contain, so `find_bounds` can only match the run this file asked
/// for.
const LABEL: &str = "ZZZ";

/// The two font sizes swapped between the paired runs. Far enough apart
/// that no rounding, hinting or fallback difference could account for
/// the gap.
const BIG_PT: f32 = 32.0;
const SMALL_PT: f32 = 5.0;

/// `font_desc` strings for [`Backend::set_ui_font`] matching the two
/// sizes above.
const BIG_UI_FONT: &str = "Sans 32";
const SMALL_UI_FONT: &str = "Sans 5";

/// Row pitch and column pitch pinned on the backend before every paint,
/// so the two runs of a pair lay out identically and the *only* thing
/// differing between them is which font shapes the glyphs. Without this
/// the editor font's own metrics would drive the layout (`gtk/run.rs`'s
/// `render_frame` derives `current_line_height`/`current_char_width`
/// from the editor font every frame), making the big-chrome run and the
/// big-editor run paint different geometry as well as different glyphs.
/// Sized generously enough that a 32pt run still fits the row it is
/// painted into.
const PINNED_LINE_HEIGHT: f32 = 40.0;
const PINNED_CHAR_WIDTH: f32 = 20.0;

fn id(suffix: &str) -> WidgetId {
    WidgetId::new(format!("font-role-{suffix}"))
}

/// Minimal [`AppLogic`] that installs a chrome/editor font pair and
/// paints one primitive through `paint`.
struct PaintApp<F> {
    ui_font_desc: &'static str,
    editor_pt: f32,
    paint: F,
}

impl<F: Fn(&mut dyn Backend, Rect)> AppLogic for PaintApp<F> {
    type AreaId = ();

    fn setup(&mut self, backend: &mut dyn Backend) {
        backend.set_editor_font("Monospace", self.editor_pt);
        backend.set_ui_font(self.ui_font_desc);
    }

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        backend.set_current_line_height(PINNED_LINE_HEIGHT);
        backend.set_current_char_width(PINNED_CHAR_WIDTH);
        (self.paint)(backend, Rect::new(4.0, 4.0, (W - 8) as f32, (H - 8) as f32));
    }

    fn handle(&mut self, _event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        Reaction::Continue
    }
}

/// Width (pixels) of the `needle`-bearing run `paint` painted, with
/// `ui_font_desc` as the chrome font and `editor_pt`-sized Monospace as
/// the editor font.
fn painted_run_width<F: Fn(&mut dyn Backend, Rect)>(
    name: &str,
    needle: &str,
    ui_font_desc: &'static str,
    editor_pt: f32,
    paint: F,
) -> f32 {
    let driver = GtkDriver::new(
        PaintApp {
            ui_font_desc,
            editor_pt,
            paint,
        },
        W,
        H,
    );
    match driver.find_bounds(needle) {
        Some(bounds) => bounds.width,
        None => panic!(
            "{name}: nothing containing {needle:?} was painted with chrome font \
             {ui_font_desc:?} / editor font Monospace {editor_pt}pt, so this scenario \
             cannot say anything about the font role. Painted runs: {:?}",
            driver.painted_texts()
        ),
    }
}

/// Asserts `paint` paints in [`quadraui::FontRole::Chrome`]: the painted
/// run's width tracks the chrome font's size, not the editor font's (see
/// this file's module doc).
fn assert_paints_in_chrome_font<F>(name: &str, paint: F)
where
    F: Fn(&mut dyn Backend, Rect) + Copy,
{
    let big_chrome = painted_run_width(name, LABEL, BIG_UI_FONT, SMALL_PT, paint);
    let big_editor = painted_run_width(name, LABEL, SMALL_UI_FONT, BIG_PT, paint);
    assert!(
        big_chrome > 0.0 && big_editor > 0.0,
        "{name}: both font configurations must paint a measurable run: \
         big_chrome={big_chrome}, big_editor={big_editor}"
    );
    assert!(
        big_chrome > big_editor * 3.0,
        "{name} must paint in FontRole::Chrome, not FontRole::Editor — a {BIG_PT}pt chrome \
         font should paint a far wider run than a {SMALL_PT}pt one if the chrome font really \
         drives this primitive's glyphs: big_chrome={big_chrome} ({BIG_PT}pt chrome / \
         {SMALL_PT}pt editor), big_editor={big_editor} ({SMALL_PT}pt chrome / {BIG_PT}pt \
         editor)"
    );
}

/// Asserts `paint` paints in [`quadraui::FontRole::Editor`]: the painted
/// run's width tracks the editor font's size, not the chrome font's —
/// the mirror image of [`assert_paints_in_chrome_font`] above.
fn assert_paints_in_editor_font<F>(name: &str, paint: F)
where
    F: Fn(&mut dyn Backend, Rect) + Copy,
{
    assert_run_paints_in_editor_font(name, LABEL, paint)
}

/// [`assert_paints_in_editor_font`] for a primitive whose widest painted
/// run can't carry the whole of [`LABEL`] — `Terminal`, which paints one
/// run per grid cell.
fn assert_run_paints_in_editor_font<F>(name: &str, needle: &str, paint: F)
where
    F: Fn(&mut dyn Backend, Rect) + Copy,
{
    let big_chrome = painted_run_width(name, needle, BIG_UI_FONT, SMALL_PT, paint);
    let big_editor = painted_run_width(name, needle, SMALL_UI_FONT, BIG_PT, paint);
    assert!(
        big_chrome > 0.0 && big_editor > 0.0,
        "{name}: both font configurations must paint a measurable run: \
         big_chrome={big_chrome}, big_editor={big_editor}"
    );
    assert!(
        big_editor > big_chrome * 3.0,
        "{name} must paint in FontRole::Editor, not FontRole::Chrome — a {BIG_PT}pt editor \
         font should paint a far wider run than a {SMALL_PT}pt one if the editor font really \
         drives this primitive's glyphs: big_editor={big_editor} ({BIG_PT}pt editor / \
         {SMALL_PT}pt chrome), big_chrome={big_chrome} ({SMALL_PT}pt editor / {BIG_PT}pt \
         chrome)"
    );
}

/// A plain `TextDisplay` (`monospace: false`, the default) paints in the
/// chrome font — most of what a display streams (a warning, a status
/// line) is prose, not code.
#[test]
fn draw_text_display_paints_in_chrome_font_by_default() {
    assert_paints_in_chrome_font("draw_text_display (default)", |b, area| {
        let td = TextDisplay {
            id: id("text-display-chrome"),
            lines: vec![TextDisplayLine {
                spans: vec![StyledSpan::plain(LABEL)],
                decoration: Decoration::Normal,
                timestamp: None,
            }],
            scroll_offset: 0,
            items_window: None,
            auto_scroll: true,
            max_lines: 0,
            has_focus: false,
            title: None,
            show_scrollbar: false,
            monospace: false,
        };
        b.draw_dyn(area, &td, &());
    });
}

/// `monospace: true` opts a `TextDisplay` into the editor font, for
/// content that is genuinely code or a fixed-width grid.
#[test]
fn draw_text_display_paints_in_editor_font_when_monospace() {
    assert_paints_in_editor_font("draw_text_display (monospace)", |b, area| {
        let td = TextDisplay {
            id: id("text-display"),
            lines: vec![TextDisplayLine {
                spans: vec![StyledSpan::plain(LABEL)],
                decoration: Decoration::Normal,
                timestamp: None,
            }],
            scroll_offset: 0,
            items_window: None,
            auto_scroll: true,
            max_lines: 0,
            has_focus: false,
            title: None,
            show_scrollbar: false,
            monospace: true,
        };
        b.draw_dyn(area, &td, &());
    });
}

/// `Terminal` is editor-class: its cell glyphs must stay monospace at
/// the editor font's size even though the surface they paint through
/// defaults to chrome. One run per cell, so the needle is one glyph —
/// see this file's module doc.
#[test]
fn terminal_paints_in_editor_font() {
    const CELL: &str = "Z";
    assert_run_paints_in_editor_font("Terminal", CELL, |b, area| {
        let mut term = Terminal::default();
        term.id = id("terminal");
        term.cells = vec![vec![TerminalCell {
            text: CELL.to_string(),
            fg: Color::rgb(220, 220, 220),
            bg: Color::rgb(30, 30, 30),
            bold: false,
            italic: false,
            underline: false,
            dim: false,
            selected: false,
            is_cursor: false,
            cursor_shape: TerminalCursorShape::Block,
            cursor_blinking: false,
            is_find_match: false,
            is_find_active: false,
        }]];
        quadraui::DrawsPrimitives::draw_primitive(b, area, &term);
    });
}

/// `DiffView` is editor-class for the same reason `Terminal` is: both
/// panes show file content on a column grid, so a chrome-font row would
/// stop lining up with the editor the diff was opened from.
#[test]
fn draw_diff_view_paints_in_editor_font() {
    assert_paints_in_editor_font("DiffView", |b, area| {
        let view = DiffView {
            id: id("diff-view"),
            left: LABEL.to_string(),
            right: "other".to_string(),
            left_label: None,
            right_label: None,
            hunks: vec![DiffHunk {
                left_start: 1,
                right_start: 1,
                rows: vec![DiffRow {
                    left: Some(LABEL.to_string()),
                    right: Some("other".to_string()),
                    kind: DiffRowKind::Changed,
                }],
            }],
            mode: DiffMode::SideBySide,
            editability: DiffEditability::ReadOnly,
            scroll_offset: 0,
            focused_pane: DiffPane::Left,
            has_focus: false,
        };
        let _ = b.draw_primitive(area, &view);
    });
}

// `DataTable` is covered by `gtk_data_table_uses_ui_font_not_editor_font`
// in `src/gtk/backend.rs`'s own test module, with a pixel-ink scan as the
// oracle.

#[test]
fn draw_form_paints_in_chrome_font() {
    assert_paints_in_chrome_font("draw_form", |b, area| {
        let form = Form {
            id: id("form"),
            fields: vec![FormField {
                id: id("form-field"),
                label: StyledText::plain(LABEL),
                kind: FieldKind::ReadOnly {
                    value: StyledText::plain("value"),
                },
                hint: StyledText::default(),
                disabled: false,
                validation: None,
                label_position: None,
                label_align: None,
                label_width: None,
                tab_index: None,
                control_width: None,
                min_control_width: None,
                row_align: None,
            }],
            focused_field: None,
            scroll_offset: 0,
            has_focus: false,
            label_position: Default::default(),
            label_align: Default::default(),
            label_width: None,
            control_width: Default::default(),
            min_control_width: None,
            spacing: Default::default(),
        };
        quadraui::DrawsPrimitives::draw_dyn(b, area, &form, &());
    });
}

#[test]
fn draw_toast_overlay_paints_in_chrome_font() {
    assert_paints_in_chrome_font("draw_toast_overlay", |b, area| {
        let stack = ToastOverlay {
            id: id("toast-stack"),
            corner: ToastCorner::BottomRight,
            toasts: vec![Toast {
                id: id("toast"),
                title: LABEL.to_string(),
                body: String::new(),
                severity: ToastSeverity::Info,
                actions: vec![],
                accent: None,
            }],
            focus: None,
        };
        b.draw_dyn(area, &stack, &());
    });
}

#[test]
fn draw_palette_paints_in_chrome_font() {
    assert_paints_in_chrome_font("draw_palette", |b, area| {
        let mut palette = Palette::default();
        palette.id = id("palette");
        palette.title = "Palette".to_string();
        palette.items = vec![PaletteItem {
            text: StyledText::plain(LABEL),
            detail: None,
            icon: None,
            match_positions: vec![],
            depth: 0,
            expandable: false,
            expanded: false,
        }];
        quadraui::DrawsPrimitives::draw_dyn(b, area, &palette, &());
    });
}

/// `TextInput` is chrome (not in
/// `crate::font_role::EditorClassPrimitive::ALL`) — a search box or
/// find/replace field, not the code editor itself.
#[test]
fn draw_text_input_paints_in_chrome_font() {
    assert_paints_in_chrome_font("draw_text_input", |b, area| {
        let ti = TextInput::new(id("text-input")).with_lines(vec![LABEL.to_string()]);
        b.draw_dyn(area, &ti, &());
    });
}

/// The completions popup is chrome, like every other floating chrome
/// overlay — autocomplete candidates are chrome UI, not the editor's own
/// content.
#[test]
fn draw_completions_paints_in_chrome_font() {
    assert_paints_in_chrome_font("draw_completions", |b, area| {
        let mut completions = Completions::default();
        completions.id = id("completions");
        completions.items = vec![CompletionItem {
            label: StyledText::plain(LABEL),
            detail: None,
            documentation: None,
            kind: CompletionKind::Method,
            icon: None,
        }];
        completions.has_focus = true;
        let layout = completions.layout(
            area.x,
            area.y,
            PINNED_LINE_HEIGHT,
            area,
            area.width.min(200.0),
            area.height.min(200.0),
            |_| CompletionItemMeasure::new(PINNED_LINE_HEIGHT),
        );
        b.draw_dyn(layout.bounds, &completions, &());
    });
}

/// `Spinner`'s label (e.g. "Indexing…") is chrome — a status indicator,
/// not editor content.
#[test]
fn spinner_paints_in_chrome_font() {
    assert_paints_in_chrome_font("draw_dyn(Spinner)", |b, area| {
        let spinner = Spinner {
            id: id("spinner"),
            label: LABEL.to_string(),
            frame_idx: 0,
            accent: None,
        };
        let _ = quadraui::DrawsPrimitives::draw_dyn(b, area, &spinner, &());
    });
}

/// Tooltip text is chrome, like every other floating overlay. Its GTK
/// call site (`GtkBackend::draw_tooltip_with_chrome`) paints through its
/// own `(cr, pango_layout)` pair rather than `PaintSurface`.
#[test]
fn draw_tooltip_paints_in_chrome_font() {
    assert_paints_in_chrome_font("draw_tooltip", |b, area| {
        let tooltip = Tooltip {
            id: id("tooltip"),
            text: LABEL.to_string(),
            styled_lines: None,
            placement: Default::default(),
            bg: None,
            fg: None,
            chrome: Default::default(),
        };
        let layout = tooltip.layout(
            Rect::new(area.x, area.y, 10.0, 10.0),
            area,
            // Height must clear `text_top` (2px past the top edge) plus
            // one full `PINNED_LINE_HEIGHT` row, or
            // `native_surface_paint::paint` breaks out before drawing
            // any text — give it generous headroom.
            TooltipMeasure::new(160.0, PINNED_LINE_HEIGHT + 20.0),
            4.0,
        );
        b.draw_dyn(layout.bounds, &tooltip, &());
    });
}

/// `MessageList` rows are chrome — a transcript panel, not editor
/// content. Absent from both `ChromePrimitive::ALL` and
/// `EditorClassPrimitive::ALL` in `crate::font_role`, so per that
/// module's policy it is chrome by default.
#[test]
fn draw_message_list_paints_in_chrome_font() {
    assert_paints_in_chrome_font("MessageList", |b, area| {
        let list = MessageList {
            id: id("message-list"),
            rows: vec![MessageRow::new(LABEL, Color::rgb(220, 220, 220), 0.0)],
            scroll_top: 0,
        };
        b.draw_primitive(area, &list);
    });
}

/// A styled `MessageList` row with `scale` 2.0 (a markdown H1) paints its
/// glyphs at twice the chrome font's size, so its run is wider and taller
/// than an unscaled row of the same length.
#[test]
fn message_list_scaled_row_paints_larger_glyphs() {
    let driver = GtkDriver::new(
        PaintApp {
            ui_font_desc: "Sans 10",
            editor_pt: 10.0,
            paint: |b: &mut dyn Backend, area: Rect| {
                let list = MessageList {
                    id: id("message-list-scale"),
                    rows: vec![
                        MessageRow::styled(
                            StyledText {
                                spans: vec![StyledSpan::plain("HEADINGX")],
                            },
                            Color::rgb(220, 220, 220),
                            0.0,
                            2.0,
                        ),
                        MessageRow::styled(
                            StyledText {
                                spans: vec![StyledSpan::plain("BODYTEXT")],
                            },
                            Color::rgb(220, 220, 220),
                            0.0,
                            1.0,
                        ),
                    ],
                    scroll_top: 0,
                };
                b.draw_primitive(area, &list);
            },
        },
        W,
        H,
    );
    let heading = driver
        .find_bounds("HEADINGX")
        .unwrap_or_else(|| panic!("no heading run: {:?}", driver.painted_texts()));
    let body = driver
        .find_bounds("BODYTEXT")
        .unwrap_or_else(|| panic!("no body run: {:?}", driver.painted_texts()));
    assert!(
        heading.width > body.width * 1.5 && heading.height > body.height * 1.5,
        "a scale-2.0 row must paint larger glyphs than a scale-1.0 row: \
         heading={heading:?}, body={body:?}"
    );
}
