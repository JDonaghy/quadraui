#![cfg(feature = "tui")]
//! Black-box `TuiDriver` screen tests for [`render`], this crate's own
//! "L3 widget render path" adapter that turns a `quadraui_editor`
//! decoration layer into fields the real `Editor`/`EditorLine` widget
//! already paints.
//!
//! [`render`] lives in this test file rather than on `quadraui_editor`
//! itself: that crate carries no dependency on `quadraui` (so it has no
//! way to build an `EditorLine`), and `quadraui` carries no *regular*
//! dependency on `quadraui_editor` (so it has no way to read a
//! `Decorations`) — only this crate's dev-dependencies see both sides.
//! `render::severity`/`git_status`/`style` are the whole of that
//! boundary, converting `quadraui_editor`'s own decoration-severity/
//! style types into this crate's widget-primitive ones.
//!
//! Each `#[test]` here is one decoration layer's screen test; the last
//! two cover the documented z-order [`render`]'s module doc promises
//! (semantic tokens over syntax, search matches over both).

use quadraui::tui::ratatui_color;
use quadraui::tui::testing::{Modifier, TuiDriver};
use quadraui::{
    AppLogic, Backend, Color, Editor, EditorCursor, EditorCursorPos, EditorCursorShape, EditorLine,
    EditorStyle, EditorStyledSpan, FrameTree, GitLineStatus, Reaction, Rect, ScreenLayout, Surface,
    Theme, UiEvent, WidgetId,
};
use quadraui_editor::decorations::{bracket_match, indent_guides};
use quadraui_editor::{DecorationStyle, Decorations, Diagnostic, GutterSign, SemanticToken};
use quadraui_editor::{
    DiagnosticSeverity as EdDiagnosticSeverity, GitLineStatus as EdGitLineStatus,
};
use quadraui_editor::{Document, UndoKind};
use quadraui_text::{Pos, Range};

#[path = "../support/editor_decorations_render.rs"]
mod render;

const COLS: u16 = 30;
const ROWS: u16 = 6;
const AREA: Rect = Rect::new(0.0, 0.0, COLS as f32, ROWS as f32);

fn editor_id() -> WidgetId {
    WidgetId::new("editor:decorations")
}

fn base_line(line_idx: usize, text: &str) -> EditorLine {
    EditorLine {
        raw_text: text.to_string(),
        gutter_text: String::new(),
        spans: vec![],
        line_idx,
        is_current_line: false,
        is_fold_header: false,
        folded_line_count: 0,
        git_diff: None,
        diff_status: None,
        diagnostics: vec![],
        spell_errors: vec![],
        is_breakpoint: false,
        is_conditional_bp: false,
        is_dap_current: false,
        is_wrap_continuation: false,
        segment_col_offset: 0,
        annotation: None,
        annotation_runs: Vec::new(),
        ghost_suffix: None,
        is_ghost_continuation: false,
        indent_guides: vec![],
        colorcolumns: vec![],
    }
}

fn plain_style(r: u8, g: u8, b: u8) -> EditorStyle {
    EditorStyle {
        fg: Color::rgb(r, g, b),
        bg: None,
        bold: false,
        italic: false,
        font_scale: 1.0,
    }
}

/// `quadraui_editor::DecorationStyle` version of [`plain_style`], for a
/// [`SemanticToken`] — [`render::style`] is the boundary that converts
/// it into [`EditorStyle`].
fn plain_decoration_style(r: u8, g: u8, b: u8) -> DecorationStyle {
    DecorationStyle {
        fg: (r, g, b, 255),
        bg: None,
        bold: false,
        italic: false,
        font_scale: 1.0,
    }
}

/// One editor drawn as a `Surface::Widget`, no event handling needed —
/// every test here only reads the painted screen.
struct DecorationsApp {
    editor: Editor,
}

impl AppLogic for DecorationsApp {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let mut frame = ScreenLayout::new();
        frame.push(Surface::Widget {
            rect: AREA,
            widget: Box::new(self.editor.clone()),
        });
        frame.draw(backend);
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        let mut tree = FrameTree::new();
        tree.push(self.editor.id, AREA, Box::new(self.editor.clone()));
        tree
    }

    fn handle(&mut self, _event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        Reaction::Continue
    }
}

fn driver(editor: Editor) -> TuiDriver<DecorationsApp> {
    TuiDriver::new(DecorationsApp { editor }, COLS, ROWS)
}

#[test]
fn diagnostics_layer_underlines_its_range_and_marks_the_gutter() {
    let mut decorations = Decorations::new();
    decorations.diagnostics.insert(
        Range::new(Pos::new(0, 4), Pos::new(0, 7)),
        Diagnostic {
            severity: EdDiagnosticSeverity::Error,
            message: "unused".into(),
        },
    );

    let mut line = base_line(0, "let bad = 1;");
    render::apply_line(&mut line, &decorations, 4, plain_style(255, 255, 0));
    let gutter_map = render::diagnostic_gutter(&decorations);

    let editor = Editor::new(editor_id(), AREA)
        .with_lines(vec![line])
        .with_total_lines(1)
        .with_diagnostic_gutter(gutter_map)
        .with_gutter_char_width(1)
        .with_is_active(true);
    let driver = driver(editor);

    let theme = Theme::default();
    // "bad" sits at buffer columns 4..7; the one-column gutter shifts the
    // text area right by one screen cell.
    let style = driver.style_at(5, 0).expect("underlined cell");
    assert!(style.modifiers.contains(Modifier::UNDERLINED));
    assert_eq!(style.fg, ratatui_color(theme.diagnostic_error));
    // The gutter marker (col 0, no breakpoints) is the diagnostic glyph.
    assert!(driver.screen_contains("●"), "{}", driver.screen());
}

#[test]
fn spell_errors_layer_underlines_the_misspelled_word() {
    let mut decorations = Decorations::new();
    decorations
        .spell_errors
        .insert(Range::new(Pos::new(0, 0), Pos::new(0, 3)), ());

    let mut line = base_line(0, "teh cat sat");
    render::apply_line(&mut line, &decorations, 4, plain_style(255, 255, 0));

    let editor = Editor::new(editor_id(), AREA)
        .with_lines(vec![line])
        .with_total_lines(1)
        .with_is_active(true);
    let driver = driver(editor);

    let theme = Theme::default();
    let style = driver.style_at(0, 0).expect("underlined cell");
    assert!(style.modifiers.contains(Modifier::UNDERLINED));
    assert_eq!(style.fg, ratatui_color(theme.spell_error));
}

/// A gutter sign or blame line's anchor convention: the full-line range
/// `(line_idx, 0)..(line_idx + 1, 0)`, not a zero-width point — so
/// deleting the line drops the decoration instead of relocating it onto
/// whatever line slides into its place.
fn whole_line(line_idx: usize) -> Range {
    Range::new(Pos::new(line_idx, 0), Pos::new(line_idx + 1, 0))
}

#[test]
fn gutter_signs_layer_paints_the_git_column() {
    let mut decorations = Decorations::new();
    decorations.gutter_signs.insert(
        whole_line(0),
        GutterSign {
            status: EdGitLineStatus::Modified,
        },
    );

    let mut line = base_line(0, "fn main() {}");
    line.gutter_text = "1".to_string();
    render::apply_line(&mut line, &decorations, 4, plain_style(255, 255, 0));
    assert_eq!(line.git_diff, Some(GitLineStatus::Modified));

    let editor = Editor::new(editor_id(), AREA)
        .with_lines(vec![line])
        .with_total_lines(1)
        .with_gutter_char_width(1)
        .with_has_git_diff(true)
        .with_is_active(true);
    let driver = driver(editor);

    let theme = Theme::default();
    let style = driver.style_at(0, 0).expect("gutter cell");
    assert_eq!(style.fg, ratatui_color(theme.git_modified));
}

#[test]
fn ghost_text_layer_paints_after_the_cursor() {
    let mut decorations = Decorations::new();
    decorations
        .ghost_text
        .insert(Range::at(Pos::new(0, 3)), " world".to_string());

    let mut line = base_line(0, "foo");
    render::apply_line(&mut line, &decorations, 4, plain_style(255, 255, 0));
    assert_eq!(line.ghost_suffix, Some(" world".to_string()));

    let editor = Editor::new(editor_id(), AREA)
        .with_lines(vec![line])
        .with_total_lines(1)
        .with_is_active(true)
        .with_cursor(EditorCursor {
            pos: EditorCursorPos {
                view_line: 0,
                col: 3,
            },
            shape: EditorCursorShape::Bar,
        });
    let driver = driver(editor);

    assert!(driver.screen_contains("foo world"), "{}", driver.screen());
    let theme = Theme::default();
    let style = driver.style_at(4, 0).expect("ghost text cell");
    assert_eq!(style.fg, ratatui_color(theme.ghost_text_fg));
}

#[test]
fn blame_layer_paints_as_a_trailing_annotation() {
    let mut decorations = Decorations::new();
    decorations
        .blame
        .insert(whole_line(0), "jdoe, 2 days ago".to_string());

    let mut line = base_line(0, "fn main() {}");
    render::apply_line(&mut line, &decorations, 4, plain_style(255, 255, 0));

    let editor = Editor::new(editor_id(), AREA)
        .with_lines(vec![line])
        .with_total_lines(1)
        .with_is_active(true);
    let driver = driver(editor);

    assert!(
        driver.screen_contains("jdoe, 2 days ago"),
        "{}",
        driver.screen()
    );
}

/// Acceptance: a gutter sign and a blame annotation are dropped — not
/// relocated onto the line that slides into their place — when the line
/// they're anchored to is deleted from the document.
#[test]
fn gutter_sign_and_blame_are_dropped_when_their_line_is_deleted() {
    let mut decorations = Decorations::new();
    decorations.gutter_signs.insert(
        whole_line(1),
        GutterSign {
            status: EdGitLineStatus::Modified,
        },
    );
    decorations
        .blame
        .insert(whole_line(1), "jdoe, 2 days ago".to_string());

    // Line 1 ("bbb") is deleted outright; line 2 ("ccc") slides up to
    // take its place and must come up with no gutter sign or blame.
    decorations.notify_edit(&quadraui_text::Edit::delete(whole_line(1)));

    let mut line0 = base_line(0, "aaa");
    let mut line1 = base_line(1, "ccc");
    render::apply_line(&mut line0, &decorations, 4, plain_style(255, 255, 0));
    render::apply_line(&mut line1, &decorations, 4, plain_style(255, 255, 0));

    assert_eq!(line0.git_diff, None);
    assert!(line0.annotation_runs.is_empty());
    assert_eq!(line1.git_diff, None);
    assert!(line1.annotation_runs.is_empty());

    let editor = Editor::new(editor_id(), AREA)
        .with_lines(vec![line0, line1])
        .with_total_lines(2)
        .with_gutter_char_width(1)
        .with_has_git_diff(true)
        .with_is_active(true);
    let driver = driver(editor);

    assert!(
        !driver.screen_contains("jdoe, 2 days ago"),
        "{}",
        driver.screen()
    );
}

#[test]
fn indent_guides_layer_draws_a_rule_at_each_nested_level() {
    let guides = indent_guides::for_line("        let x = 1;", 4);
    assert_eq!(guides, vec![4]);

    let mut line = base_line(0, "        let x = 1;");
    line.indent_guides = guides;

    let editor = Editor::new(editor_id(), AREA)
        .with_lines(vec![line])
        .with_total_lines(1)
        .with_is_active(true);
    let driver = driver(editor);

    assert!(driver.screen_contains("│"), "{}", driver.screen());
}

#[test]
fn bracket_match_is_computed_from_the_document_and_painted_as_a_highlight() {
    let doc = Document::from_text("fn main() {}", UndoKind::Linear);
    let pair = bracket_match::find_match(&doc, Pos::new(0, 10));
    assert_eq!(pair, Some((Pos::new(0, 10), Pos::new(0, 11))));

    let line = base_line(0, "fn main() {}");
    let positions = render::bracket_match_positions(std::slice::from_ref(&line), pair);
    assert_eq!(positions, vec![(0, 10), (0, 11)]);

    let editor = Editor::new(editor_id(), AREA)
        .with_lines(vec![line])
        .with_total_lines(1)
        .with_bracket_match_positions(positions)
        .with_is_active(true);
    let driver = driver(editor);

    let theme = Theme::default();
    assert_eq!(
        driver.style_at(10, 0).unwrap().bg,
        ratatui_color(theme.bracket_match_bg)
    );
    assert_eq!(
        driver.style_at(11, 0).unwrap().bg,
        ratatui_color(theme.bracket_match_bg)
    );
}

/// Composed z-order: a base (syntax) span, a semantic token overriding
/// part of it, and a search match overriding part of *that* — each
/// layer's own colour wins exactly where [`render::merge_spans`]'s
/// module doc says it should.
#[test]
fn semantic_tokens_and_search_matches_compose_in_the_documented_z_order() {
    let mut decorations = Decorations::new();
    // "needle" at columns 0..6 gets a semantic token colour.
    decorations.semantic_tokens.insert(
        Range::new(Pos::new(0, 0), Pos::new(0, 6)),
        SemanticToken {
            style: plain_decoration_style(0, 255, 0),
        },
    );
    // A search hit on columns 2..4, inside the semantic token's range,
    // must still win there.
    decorations
        .search_matches
        .insert(Range::new(Pos::new(0, 2), Pos::new(0, 4)), ());

    let mut line = base_line(0, "needle haystack");
    // Base syntax span over the whole line.
    line.spans = vec![EditorStyledSpan {
        start_byte: 0,
        end_byte: line.raw_text.len(),
        style: plain_style(200, 200, 200),
    }];
    render::apply_line(&mut line, &decorations, 4, plain_style(255, 165, 0));

    let editor = Editor::new(editor_id(), AREA)
        .with_lines(vec![line])
        .with_total_lines(1)
        .with_is_active(true);
    let driver = driver(editor);

    // Column 8 ("haystack"): only the base span covers it.
    assert_eq!(
        driver.style_at(8, 0).unwrap().fg,
        ratatui_color(Color::rgb(200, 200, 200))
    );
    // Column 0 ("n" of "needle"): semantic token, not overlapped by search.
    assert_eq!(
        driver.style_at(0, 0).unwrap().fg,
        ratatui_color(Color::rgb(0, 255, 0))
    );
    // Column 2 ("e" of "needle"): inside the search match, topmost layer.
    assert_eq!(
        driver.style_at(2, 0).unwrap().fg,
        ratatui_color(Color::rgb(255, 165, 0))
    );
}
