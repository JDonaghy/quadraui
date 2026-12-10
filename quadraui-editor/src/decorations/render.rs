//! Converts a [`super::Decorations`] into the fields `quadraui`'s
//! `Editor`/`EditorLine` widget primitive already carries for exactly
//! this purpose — the "L3 widget render path" a host drives once per
//! visible line, instead of re-implementing diagnostic/spell/ghost/gutter
//! painting itself. A host still owns `EditorLine::raw_text`,
//! `gutter_text`, cursor/fold flags and any base syntax-highlight
//! `spans` it wants on the line; [`apply_line`] only *adds to* an
//! already-built line.
//!
//! ## Z-order
//!
//! Every decoration kind paints through its own `EditorLine`/`Editor`
//! channel, so most never compete for the same pixels: a diagnostic
//! squiggle, a spell squiggle, a gutter sign and an indent guide are
//! each their own field, painted independently by the existing
//! rasteriser. The one place two layers *can* paint over the same byte
//! range is `EditorLine::spans` — [`merge_spans`] defines that order,
//! lowest to highest, matching how the rasteriser composites a `Vec`
//! of spans (a later entry fully overrides an earlier one's style on
//! any column both cover):
//!
//! 1. the base spans the caller already set on the line (syntax
//!    highlighting, from `quadraui-syntax` or any other highlighter);
//! 2. [`super::Decorations::semantic_tokens`] — an LSP semantic token is
//!    higher-fidelity than a grammar-only guess, so it overrides the
//!    base style on its range;
//! 3. [`super::Decorations::search_matches`] — the topmost layer; a
//!    search hit always stays visible even over a semantic token.

use super::Decorations;
use quadraui::{
    AnnotationRun, DiagnosticMark, DiagnosticSeverity, EditorLine, EditorStyle, EditorStyledSpan,
    GitLineStatus, SpellMark,
};
use quadraui_text::Pos;
use std::collections::HashMap;

/// Fills in every decoration field [`EditorLine`] has from `decorations`
/// and the line's own text, for `line.line_idx`: `diagnostics`,
/// `spell_errors`, `git_diff` (from a gutter sign), `annotation_runs`
/// (blame), `ghost_suffix`, `indent_guides` and `spans`. Leaves
/// `raw_text`, `gutter_text` and every cursor/fold/diff flag the caller
/// already set untouched.
pub fn apply_line(
    line: &mut EditorLine,
    decorations: &Decorations,
    indent_width: usize,
    search_style: EditorStyle,
) {
    let line_idx = line.line_idx;
    let text = line.raw_text.trim_end_matches('\n').to_string();
    let char_len = text.chars().count();

    line.diagnostics = diagnostics_for_line(decorations, line_idx, char_len);
    line.spell_errors = spell_errors_for_line(decorations, line_idx, char_len);
    if let Some(status) = gutter_sign_for_line(decorations, line_idx) {
        line.git_diff = Some(status);
    }
    if let Some(blame_text) = blame_for_line(decorations, line_idx) {
        line.annotation_runs = vec![AnnotationRun {
            text: blame_text,
            fg: None,
        }];
    }
    if let Some(ghost) = ghost_text_for_line(decorations, line_idx) {
        line.ghost_suffix = Some(ghost);
    }
    line.indent_guides = super::indent_guides::for_line(&text, indent_width);
    line.spans = merge_spans(&line.spans, decorations, line_idx, &text, search_style);
}

/// [`EditorLine::diagnostics`] for buffer line `line_idx`.
pub fn diagnostics_for_line(
    decorations: &Decorations,
    line_idx: usize,
    char_len: usize,
) -> Vec<DiagnosticMark> {
    decorations
        .diagnostics
        .on_line(line_idx)
        .map(|(_, start, end, d)| DiagnosticMark {
            start_col: start,
            end_col: end.unwrap_or(char_len),
            severity: d.severity,
            message: d.message.clone(),
        })
        .collect()
}

/// [`EditorLine::spell_errors`] for buffer line `line_idx`.
pub fn spell_errors_for_line(
    decorations: &Decorations,
    line_idx: usize,
    char_len: usize,
) -> Vec<SpellMark> {
    decorations
        .spell_errors
        .on_line(line_idx)
        .map(|(_, start, end, ())| SpellMark {
            start_col: start,
            end_col: end.unwrap_or(char_len),
        })
        .collect()
}

/// The gutter sign anchored to buffer line `line_idx`, if any. A gutter
/// sign is a whole-line decoration, by convention the *full-line* range
/// `(line_idx, 0)..(line_idx + 1, 0)` — not a zero-width point. Only the
/// range's `start.line` matters for this lookup, but the range must be
/// non-empty and span the whole line so [`super::RangeLayer::notify_edit`]
/// drops the entry (rather than relocating it to whatever line slides
/// into `line_idx`'s place) when the line it names is deleted.
pub fn gutter_sign_for_line(decorations: &Decorations, line_idx: usize) -> Option<GitLineStatus> {
    decorations
        .gutter_signs
        .iter()
        .find(|(_, range, _)| range.start.line == line_idx)
        .map(|(_, _, sign)| sign.status)
}

/// The blame annotation anchored to buffer line `line_idx`, if any — same
/// full-line convention as [`gutter_sign_for_line`].
pub fn blame_for_line(decorations: &Decorations, line_idx: usize) -> Option<String> {
    decorations
        .blame
        .iter()
        .find(|(_, range, _)| range.start.line == line_idx)
        .map(|(_, _, text)| text.clone())
}

/// The ghost/inline text anchored to buffer line `line_idx`, if any.
/// Unlike [`gutter_sign_for_line`] and [`blame_for_line`], ghost text is
/// anchored to a *point* (by convention `Range::at(pos)`, zero-width), not
/// a full-line range: it marks an insertion point (right after the
/// cursor, say), not a span of existing text, so it is meant to survive a
/// delete around it rather than being dropped — see
/// [`super::RangeLayer::notify_edit`]'s module doc. A host that anchors
/// ghost text to a column within the line still gets it back here; this
/// crate doesn't need the column to know *which* line to paint it on,
/// and `EditorLine::ghost_suffix` itself carries no column either —
/// the rasteriser always paints it starting right after the cursor.
pub fn ghost_text_for_line(decorations: &Decorations, line_idx: usize) -> Option<String> {
    decorations
        .ghost_text
        .iter()
        .find(|(_, range, _)| range.start.line == line_idx)
        .map(|(_, _, text)| text.clone())
}

/// Worst diagnostic severity per buffer line, for
/// `quadraui::Editor::diagnostic_gutter`. A line touched by diagnostics
/// of several severities keeps the worst — [`DiagnosticSeverity`]'s `Ord`
/// numbers `Error` lowest, so `min` is "worst".
pub fn diagnostic_gutter(decorations: &Decorations) -> HashMap<usize, DiagnosticSeverity> {
    let mut map: HashMap<usize, DiagnosticSeverity> = HashMap::new();
    for (_, range, diag) in decorations.diagnostics.iter() {
        for line_idx in range.start.line..=range.end.line {
            map.entry(line_idx)
                .and_modify(|sev| *sev = (*sev).min(diag.severity))
                .or_insert(diag.severity);
        }
    }
    map
}

/// `(open, close)` bracket-match positions converted to the `(view_line,
/// col)` pairs `quadraui::Editor::bracket_match_positions` wants, against
/// the currently visible `lines`. A pair whose buffer line has scrolled
/// off-screen is silently dropped, matching that field's own "up to 2
/// entries" convention — nothing to highlight once it's not visible.
pub fn bracket_match_positions(
    lines: &[EditorLine],
    pair: Option<(Pos, Pos)>,
) -> Vec<(usize, usize)> {
    let Some((open, close)) = pair else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (view_line, line) in lines.iter().enumerate() {
        if line.line_idx == open.line {
            out.push((view_line, open.col));
        }
        if line.line_idx == close.line {
            out.push((view_line, close.col));
        }
    }
    out
}

/// `line.spans` with [`super::Decorations::semantic_tokens`] and
/// [`super::Decorations::search_matches`] layered on top, in the
/// z-order documented on this module.
pub fn merge_spans(
    base: &[EditorStyledSpan],
    decorations: &Decorations,
    line_idx: usize,
    text: &str,
    search_style: EditorStyle,
) -> Vec<EditorStyledSpan> {
    let char_len = text.chars().count();
    let mut spans = base.to_vec();
    for (_, start, end, token) in decorations.semantic_tokens.on_line(line_idx) {
        if let Some(span) = span_from_cols(text, start, end.unwrap_or(char_len), token.style) {
            spans.push(span);
        }
    }
    for (_, start, end, ()) in decorations.search_matches.on_line(line_idx) {
        if let Some(span) = span_from_cols(text, start, end.unwrap_or(char_len), search_style) {
            spans.push(span);
        }
    }
    spans
}

fn span_from_cols(
    text: &str,
    start_col: usize,
    end_col: usize,
    style: EditorStyle,
) -> Option<EditorStyledSpan> {
    if start_col >= end_col {
        return None;
    }
    Some(EditorStyledSpan {
        start_byte: char_col_to_byte(text, start_col),
        end_byte: char_col_to_byte(text, end_col),
        style,
    })
}

/// Byte offset of character column `col` in `text` — `text.len()` (one
/// past the end) when `col` is at or past the end, the same convention
/// `EditorSelection::cols_on` uses for an end-of-line column.
fn char_col_to_byte(text: &str, col: usize) -> usize {
    text.char_indices()
        .nth(col)
        .map(|(b, _)| b)
        .unwrap_or(text.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decorations::{Diagnostic, GutterSign, SemanticToken};
    use quadraui::Color;
    use quadraui_text::Range;

    fn pos(line: usize, col: usize) -> Pos {
        Pos::new(line, col)
    }

    fn range(a: (usize, usize), b: (usize, usize)) -> Range {
        Range::new(pos(a.0, a.1), pos(b.0, b.1))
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

    fn base_line(line_idx: usize, text: &str) -> EditorLine {
        let mut line = EditorLine {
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
            annotation_runs: vec![],
            ghost_suffix: None,
            is_ghost_continuation: false,
            indent_guides: vec![],
            colorcolumns: vec![],
        };
        line.raw_text = text.to_string();
        line
    }

    #[test]
    fn apply_line_fills_diagnostics_and_spell_and_indent_guides() {
        let mut decorations = Decorations::new();
        decorations.diagnostics.insert(
            range((0, 4), (0, 7)),
            Diagnostic {
                severity: DiagnosticSeverity::Error,
                message: "bad".into(),
            },
        );
        decorations.spell_errors.insert(range((0, 8), (0, 12)), ());

        let mut line = base_line(0, "        teh bar");
        apply_line(&mut line, &decorations, 4, plain_style(255, 255, 0));

        assert_eq!(line.diagnostics.len(), 1);
        assert_eq!(line.diagnostics[0].start_col, 4);
        assert_eq!(line.diagnostics[0].end_col, 7);
        assert_eq!(line.spell_errors.len(), 1);
        assert_eq!(line.indent_guides, vec![4]);
    }

    /// A gutter sign or blame line's convention: the full-line range
    /// `(line_idx, 0)..(line_idx + 1, 0)`, not a zero-width point — see
    /// [`gutter_sign_for_line`]'s doc for why.
    fn whole_line(line_idx: usize) -> Range {
        range((line_idx, 0), (line_idx + 1, 0))
    }

    #[test]
    fn apply_line_fills_gutter_sign_blame_and_ghost_text() {
        let mut decorations = Decorations::new();
        decorations.gutter_signs.insert(
            whole_line(2),
            GutterSign {
                status: GitLineStatus::Modified,
            },
        );
        decorations
            .blame
            .insert(whole_line(2), "jdoe, 2 days ago".to_string());
        decorations
            .ghost_text
            .insert(Range::at(pos(2, 5)), " fn body".to_string());

        let mut line = base_line(2, "fn foo");
        apply_line(&mut line, &decorations, 4, plain_style(255, 255, 0));

        assert_eq!(line.git_diff, Some(GitLineStatus::Modified));
        assert_eq!(
            line.annotation_runs,
            vec![AnnotationRun {
                text: "jdoe, 2 days ago".into(),
                fg: None
            }]
        );
        assert_eq!(line.ghost_suffix, Some(" fn body".to_string()));
    }

    #[test]
    fn gutter_sign_and_blame_are_dropped_not_relocated_when_their_line_is_deleted() {
        let mut decorations = Decorations::new();
        decorations.gutter_signs.insert(
            whole_line(3),
            GutterSign {
                status: GitLineStatus::Modified,
            },
        );
        decorations
            .blame
            .insert(whole_line(3), "jdoe, 2 days ago".to_string());

        // Deleting exactly line 3 (`Edit::delete((3,0)..(4,0))`) must drop
        // both entries outright, not shift them onto what was line 4.
        decorations.notify_edit(&quadraui_text::Edit::delete(whole_line(3)));

        assert_eq!(gutter_sign_for_line(&decorations, 3), None);
        assert_eq!(blame_for_line(&decorations, 3), None);
        assert!(decorations.gutter_signs.is_empty());
        assert!(decorations.blame.is_empty());
    }

    #[test]
    fn gutter_sign_and_blame_are_dropped_when_deleted_by_a_wider_multiline_edit() {
        let mut decorations = Decorations::new();
        decorations.gutter_signs.insert(
            whole_line(3),
            GutterSign {
                status: GitLineStatus::Modified,
            },
        );
        decorations
            .blame
            .insert(whole_line(3), "jdoe, 2 days ago".to_string());

        // Deleting lines 2-3 together (`(2,0)..(4,0)`) must still drop the
        // line-3 entries rather than collapsing them onto line 2.
        decorations.notify_edit(&quadraui_text::Edit::delete(range((2, 0), (4, 0))));

        assert_eq!(gutter_sign_for_line(&decorations, 2), None);
        assert!(decorations.gutter_signs.is_empty());
        assert!(decorations.blame.is_empty());
    }

    #[test]
    fn merge_spans_layers_semantic_tokens_over_syntax_then_search_on_top() {
        let mut decorations = Decorations::new();
        decorations.semantic_tokens.insert(
            range((0, 0), (0, 3)),
            SemanticToken {
                style: plain_style(0, 255, 0),
            },
        );
        decorations.search_matches.insert(range((0, 1), (0, 2)), ());

        let base = vec![EditorStyledSpan {
            start_byte: 0,
            end_byte: 3,
            style: plain_style(200, 200, 200),
        }];
        let spans = merge_spans(&base, &decorations, 0, "foo bar", plain_style(255, 255, 0));

        // Base syntax span first (lowest), semantic token next, search
        // match last — the order the rasteriser composites highest-wins.
        assert_eq!(spans.len(), 3);
        assert_eq!(spans[0].style.fg, Color::rgb(200, 200, 200));
        assert_eq!(spans[1].style.fg, Color::rgb(0, 255, 0));
        assert_eq!(spans[2].style.fg, Color::rgb(255, 255, 0));
        assert_eq!(spans[2].start_byte, 1);
        assert_eq!(spans[2].end_byte, 2);
    }

    #[test]
    fn diagnostic_gutter_keeps_the_worst_severity_per_line() {
        let mut decorations = Decorations::new();
        decorations.diagnostics.insert(
            range((0, 0), (0, 3)),
            Diagnostic {
                severity: DiagnosticSeverity::Warning,
                message: "a".into(),
            },
        );
        decorations.diagnostics.insert(
            range((0, 5), (0, 8)),
            Diagnostic {
                severity: DiagnosticSeverity::Error,
                message: "b".into(),
            },
        );
        let gutter = diagnostic_gutter(&decorations);
        assert_eq!(gutter.get(&0), Some(&DiagnosticSeverity::Error));
    }

    #[test]
    fn bracket_match_positions_maps_buffer_lines_to_visible_rows() {
        let lines = vec![base_line(5, "fn main() {"), base_line(7, "}")];
        let positions = bracket_match_positions(&lines, Some((pos(5, 10), pos(7, 0))));
        assert_eq!(positions, vec![(0, 10), (1, 0)]);
    }

    #[test]
    fn bracket_match_positions_drops_a_pair_scrolled_off_screen() {
        let lines = vec![base_line(5, "fn main() {")];
        let positions = bracket_match_positions(&lines, Some((pos(5, 10), pos(50, 0))));
        assert_eq!(positions, vec![(0, 10)]);
    }
}
