//! Test-support port of `quadraui_editor::decorations`' "L3 widget render
//! path": turns a `Decorations` into the fields `quadraui`'s own
//! `Editor`/`EditorLine` widget primitive carries for exactly this
//! purpose. See `../widget_contract_editor_decorations.rs`'s module doc
//! for why this lives here (a dev-dependency-only adapter) rather than
//! as library code on either crate.
//!
//! `severity`/`git_status`/`style` are the whole of the boundary between
//! `quadraui_editor`'s own decoration-severity/style types (that crate
//! carries no dependency on `quadraui`, so it can't use this crate's
//! `DiagnosticSeverity`/`GitLineStatus`/`EditorStyle` directly) and this
//! crate's widget-primitive ones; everything else here is a plain
//! `Decorations` → `EditorLine` field mapping.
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
//! 2. [`Decorations::semantic_tokens`] — an LSP semantic token is
//!    higher-fidelity than a grammar-only guess, so it overrides the
//!    base style on its range;
//! 3. [`Decorations::search_matches`] — the topmost layer; a search
//!    hit always stays visible even over a semantic token.

use quadraui::{
    AnnotationRun, DiagnosticMark, DiagnosticSeverity, EditorLine, EditorStyle, EditorStyledSpan,
    GitLineStatus, SpellMark,
};
use quadraui_editor::decorations::Decorations;
use quadraui_text::Pos;
use std::collections::HashMap;

/// This crate's own [`DiagnosticSeverity`], for `quadraui_editor`'s.
pub fn severity(sev: quadraui_editor::DiagnosticSeverity) -> DiagnosticSeverity {
    match sev {
        quadraui_editor::DiagnosticSeverity::Error => DiagnosticSeverity::Error,
        quadraui_editor::DiagnosticSeverity::Warning => DiagnosticSeverity::Warning,
        quadraui_editor::DiagnosticSeverity::Information => DiagnosticSeverity::Information,
        quadraui_editor::DiagnosticSeverity::Hint => DiagnosticSeverity::Hint,
    }
}

/// This crate's own [`GitLineStatus`], for `quadraui_editor`'s.
pub fn git_status(status: quadraui_editor::GitLineStatus) -> GitLineStatus {
    match status {
        quadraui_editor::GitLineStatus::Added => GitLineStatus::Added,
        quadraui_editor::GitLineStatus::Modified => GitLineStatus::Modified,
        quadraui_editor::GitLineStatus::Deleted => GitLineStatus::Deleted,
    }
}

/// This crate's own [`EditorStyle`], for `quadraui_editor`'s
/// `DecorationStyle`.
pub fn style(s: quadraui_editor::DecorationStyle) -> EditorStyle {
    let (r, g, b, a) = s.fg;
    EditorStyle {
        fg: quadraui::Color::rgba(r, g, b, a),
        bg: s.bg.map(|(r, g, b, a)| quadraui::Color::rgba(r, g, b, a)),
        bold: s.bold,
        italic: s.italic,
        font_scale: s.font_scale,
    }
}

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
    line.indent_guides = quadraui_editor::decorations::indent_guides::for_line(&text, indent_width);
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
            severity: severity(d.severity),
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
/// `(line_idx, 0)..(line_idx + 1, 0)` — not a zero-width point.
pub fn gutter_sign_for_line(decorations: &Decorations, line_idx: usize) -> Option<GitLineStatus> {
    decorations
        .gutter_signs
        .iter()
        .find(|(_, range, _)| range.start.line == line_idx)
        .map(|(_, _, sign)| git_status(sign.status))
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

/// The ghost/inline text anchored to buffer line `line_idx`, if any —
/// anchored to a *point*, so it survives a delete around it rather than
/// being dropped.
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
        let sev = severity(diag.severity);
        for line_idx in range.start.line..=range.end.line {
            map.entry(line_idx)
                .and_modify(|cur| *cur = (*cur).min(sev))
                .or_insert(sev);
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

/// `line.spans` with [`Decorations::semantic_tokens`] and
/// [`Decorations::search_matches`] layered on top, in the z-order
/// documented on this module.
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
        if let Some(span) = span_from_cols(text, start, end.unwrap_or(char_len), style(token.style))
        {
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
    use quadraui_editor::decorations::Diagnostic;
    use quadraui_text::Range;

    fn range(a: (usize, usize), b: (usize, usize)) -> Range {
        Range::new(Pos::new(a.0, a.1), Pos::new(b.0, b.1))
    }

    #[test]
    fn severity_git_status_and_style_convert_every_variant() {
        assert_eq!(
            severity(quadraui_editor::DiagnosticSeverity::Hint),
            DiagnosticSeverity::Hint
        );
        assert_eq!(
            git_status(quadraui_editor::GitLineStatus::Deleted),
            GitLineStatus::Deleted
        );
        let converted = style(quadraui_editor::DecorationStyle {
            fg: (1, 2, 3, 255),
            bg: Some((4, 5, 6, 255)),
            bold: true,
            italic: true,
            font_scale: 1.5,
        });
        assert_eq!(converted.fg, quadraui::Color::rgb(1, 2, 3));
        assert_eq!(converted.bg, Some(quadraui::Color::rgb(4, 5, 6)));
        assert!(converted.bold);
        assert!(converted.italic);
        assert_eq!(converted.font_scale, 1.5);
    }

    #[test]
    fn diagnostic_gutter_keeps_the_worst_severity_per_line() {
        let mut decorations = Decorations::new();
        decorations.diagnostics.insert(
            range((0, 0), (0, 3)),
            Diagnostic {
                severity: quadraui_editor::DiagnosticSeverity::Warning,
                message: "a".into(),
            },
        );
        decorations.diagnostics.insert(
            range((0, 5), (0, 8)),
            Diagnostic {
                severity: quadraui_editor::DiagnosticSeverity::Error,
                message: "b".into(),
            },
        );
        let gutter = diagnostic_gutter(&decorations);
        assert_eq!(gutter.get(&0), Some(&DiagnosticSeverity::Error));
    }
}
