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

/// Like [`split_into_lines`], but only over the `[start_byte, end_byte)`
/// slice of `text` — a visible viewport's byte range rather than the whole
/// document — and returning exactly `line_count` entries (one per line in
/// that range), padding with empty lines if `end_byte` falls short of
/// `line_count` lines (e.g. the caller asked past the document's end).
///
/// `captures` must already be restricted to (or at least mostly contained
/// in) `[start_byte, end_byte)` — [`crate::Syntax::extract_highlights_range`]
/// guarantees this for every capture it returns; one straddling the edge is
/// still clipped correctly, same as [`split_into_lines`] does for the
/// whole-document case.
pub(crate) fn split_into_lines_range(
    text: &str,
    captures: &[(usize, usize, String)],
    start_byte: usize,
    end_byte: usize,
    line_count: usize,
) -> Vec<Vec<HighlightSpan>> {
    let end_byte = end_byte.min(text.len());
    let start_byte = start_byte.min(end_byte);

    // `(start, end)` byte range of each line's content within the window,
    // newline excluded — same construction as `split_into_lines`, just
    // bounded to `[start_byte, end_byte)` instead of the whole text.
    let mut lines: Vec<(usize, usize)> = Vec::with_capacity(line_count);
    let mut start = start_byte;
    for (i, _) in text[start_byte..end_byte].match_indices('\n') {
        lines.push((start, start_byte + i));
        start = start_byte + i + 1;
    }
    lines.push((start, end_byte));
    // `end_byte` is the caller's `start_line`-relative line count worth of
    // bytes — when it lands exactly on a line boundary (the common case:
    // the caller passes the byte offset of the first line *past* the
    // window), the loop above's final push describes that next line's own
    // empty prefix, one entry too many. Truncate it away, then pad back up
    // to `line_count` for the opposite case (a window that runs past the
    // document's actual line count).
    lines.truncate(line_count.max(1));
    while lines.len() < line_count {
        lines.push((end_byte, end_byte));
    }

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

    #[test]
    fn range_split_matches_whole_file_split_over_the_full_range() {
        let text = "ab\ncd ef\nghi\n";
        let captures = [cap(6, 8, "keyword"), cap(9, 12, "type")];
        let whole = split_into_lines(text, &captures);
        let ranged = split_into_lines_range(text, &captures, 0, text.len(), whole.len());
        assert_eq!(ranged, whole);
    }

    #[test]
    fn range_split_covers_only_the_requested_window() {
        // Lines: "aaa" "bbb" "ccc" "ddd" — window is just "bbb"/"ccc"
        // (lines 1..3), with a capture on each of the four lines.
        let text = "aaa\nbbb\nccc\nddd\n";
        let captures = [
            cap(0, 3, "a"),
            cap(4, 7, "b"),
            cap(8, 11, "c"),
            cap(12, 15, "d"),
        ];
        // Byte 4 is the start of "bbb"; byte 12 is the start of "ddd" (one
        // past the window's two lines).
        let ranged = split_into_lines_range(text, &captures, 4, 12, 2);
        assert_eq!(ranged, vec![vec![span(0, 3, "b")], vec![span(0, 3, "c")]]);
    }

    #[test]
    fn range_split_pads_past_the_document_end() {
        let text = "only\n";
        let ranged = split_into_lines_range(text, &[], 0, text.len(), 3);
        assert_eq!(ranged, vec![Vec::new(), Vec::new(), Vec::new()]);
    }
}
