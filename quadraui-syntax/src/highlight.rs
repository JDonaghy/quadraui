//! Per-line highlight spans: the shape an editor view paints from.

/// One highlighted byte range within a single line.
///
/// `start_byte`/`end_byte` are offsets into that line's text (no trailing
/// newline), the same convention as `quadraui::EditorStyledSpan`; `scope`
/// is the highlight query's capture name (`"keyword"`, `"string"`,
/// `"function.call"`, …). A host maps scopes to colours through its theme —
/// this crate never picks a colour.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct HighlightSpan {
    pub start_byte: usize,
    pub end_byte: usize,
    pub scope: String,
}

/// Splits whole-text `(start_byte, end_byte, scope)` captures into one span
/// list per line of `text`, each span relative to its line's start and
/// clipped to the line's content. Captures keep their relative order within
/// each line; empty pieces (a capture touching a line only at its newline)
/// are dropped.
pub(crate) fn split_into_lines(
    text: &str,
    captures: &[(usize, usize, String)],
) -> Vec<Vec<HighlightSpan>> {
    // `(start, end)` byte range of each line's content, newline excluded.
    let mut lines: Vec<(usize, usize)> = Vec::new();
    let mut start = 0;
    for (i, _) in text.match_indices('\n') {
        lines.push((start, i));
        start = i + 1;
    }
    lines.push((start, text.len()));

    let mut out: Vec<Vec<HighlightSpan>> = vec![Vec::new(); lines.len()];
    for (cap_start, cap_end, scope) in captures {
        let first = lines.partition_point(|&(_, line_end)| line_end < *cap_start);
        for (line, &(line_start, line_end)) in lines.iter().enumerate().skip(first) {
            if line_start >= *cap_end {
                break;
            }
            let s = (*cap_start).max(line_start);
            let e = (*cap_end).min(line_end);
            if s < e {
                out[line].push(HighlightSpan {
                    start_byte: s - line_start,
                    end_byte: e - line_start,
                    scope: scope.clone(),
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cap(start: usize, end: usize, scope: &str) -> (usize, usize, String) {
        (start, end, scope.to_string())
    }

    fn span(start_byte: usize, end_byte: usize, scope: &str) -> HighlightSpan {
        HighlightSpan {
            start_byte,
            end_byte,
            scope: scope.to_string(),
        }
    }

    #[test]
    fn single_line_capture_is_relative_to_its_line() {
        let text = "ab\ncd ef";
        let lines = split_into_lines(text, &[cap(6, 8, "keyword")]);
        assert_eq!(lines, vec![vec![], vec![span(3, 5, "keyword")]]);
    }

    #[test]
    fn multi_line_capture_splits_per_line_without_newlines() {
        let text = "x /* a\nbb\nc */ y";
        let lines = split_into_lines(text, &[cap(2, 14, "comment")]);
        assert_eq!(
            lines,
            vec![
                vec![span(2, 6, "comment")],
                vec![span(0, 2, "comment")],
                vec![span(0, 4, "comment")],
            ]
        );
    }

    #[test]
    fn capture_covering_only_a_newline_or_empty_line_is_dropped() {
        let text = "a\n\nb";
        let lines = split_into_lines(text, &[cap(1, 3, "string")]);
        assert_eq!(lines, vec![vec![], vec![], vec![]]);
    }

    #[test]
    fn empty_text_is_one_empty_line() {
        assert_eq!(split_into_lines("", &[]), vec![Vec::<HighlightSpan>::new()]);
    }

    #[test]
    fn query_order_is_kept_within_a_line() {
        let lines = split_into_lines("abc", &[cap(0, 3, "string"), cap(0, 1, "number")]);
        assert_eq!(lines[0], vec![span(0, 3, "string"), span(0, 1, "number")]);
    }
}
