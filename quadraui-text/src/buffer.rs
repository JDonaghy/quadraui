//! The read/write seam every editor layer programs against, independent of
//! how text is actually stored (`Vec<String>` for the reference
//! implementation and tests, a rope for a real editor core).

use std::borrow::Cow;

use crate::edit::{Edit, EditError};
use crate::pos::Pos;

/// Line/char read access plus [`Edit`] application.
///
/// A line never includes its trailing newline; [`TextBuffer::line_count`]
/// always reports at least `1` (an empty buffer is one empty line, matching
/// every line-oriented editor's own convention).
pub trait TextBuffer {
    /// Number of lines currently in the buffer. Always `>= 1`.
    fn line_count(&self) -> usize;

    /// The text of line `index`, with no trailing newline, or `None` if
    /// `index >= line_count()`.
    ///
    /// Returns [`Cow`] rather than `&str`: a `Vec<String>`-backed buffer can
    /// always borrow a line, but a rope (`ropey::Rope`) cannot — a line may
    /// span several of the rope's internal chunks, so a rope-backed
    /// implementation returns `Cow::Owned` whenever it has to assemble the
    /// line's text across a chunk boundary, and `Cow::Borrowed` only when
    /// the line happens to sit wholly inside one chunk.
    fn line(&self, index: usize) -> Option<Cow<'_, str>>;

    /// Number of `char`s on line `index`, or `0` if the line doesn't exist.
    fn line_len(&self, index: usize) -> usize {
        self.line(index).map_or(0, |line| line.chars().count())
    }

    /// The `char` at `pos`, or `None` if `pos` is at or past the end of its
    /// line (including a one-past-the-end position, which is valid for
    /// cursor placement but names no character).
    fn char_at(&self, pos: Pos) -> Option<char> {
        self.line(pos.line)?.chars().nth(pos.col)
    }

    /// Applies `edit` in place.
    ///
    /// # Errors
    /// Returns [`EditError`] if `edit` names a position or range outside
    /// the buffer's current content; the buffer is left unchanged.
    fn apply(&mut self, edit: Edit) -> Result<(), EditError>;

    /// The buffer's full text, lines joined with `\n`.
    fn text(&self) -> String {
        (0..self.line_count())
            .map(|i| self.line(i).unwrap_or(Cow::Borrowed("")))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// The char column of the first grapheme-cluster boundary after `col` on
/// `line`, or `line`'s char length when `col` is already in its last
/// cluster (or past its end).
///
/// Columns in this crate count `char`s, but one user-perceived character
/// can be several of them: `e` plus a combining accent, a flag (two
/// regional indicators), or a family emoji joined with U+200D. A cursor
/// motion or a one-character delete steps by this boundary so it never
/// splits one of those apart.
pub fn next_grapheme_col(line: &str, col: usize) -> usize {
    use unicode_segmentation::UnicodeSegmentation;
    let mut chars = 0;
    for grapheme in line.graphemes(true) {
        chars += grapheme.chars().count();
        if chars > col {
            return chars;
        }
    }
    chars
}

/// The char column of the last grapheme-cluster boundary before `col` on
/// `line` (`0` when `col` is `0` or inside the first cluster) — the
/// backward counterpart of [`next_grapheme_col`]. A `col` past the line's
/// end is treated as the line's end.
pub fn prev_grapheme_col(line: &str, col: usize) -> usize {
    use unicode_segmentation::UnicodeSegmentation;
    let mut boundary = 0;
    let mut chars = 0;
    for grapheme in line.graphemes(true) {
        chars += grapheme.chars().count();
        if chars >= col {
            return boundary;
        }
        boundary = chars;
    }
    boundary
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_steps_one_char_at_a_time() {
        assert_eq!(next_grapheme_col("abc", 0), 1);
        assert_eq!(next_grapheme_col("abc", 2), 3);
        assert_eq!(next_grapheme_col("abc", 3), 3);
        assert_eq!(prev_grapheme_col("abc", 3), 2);
        assert_eq!(prev_grapheme_col("abc", 1), 0);
        assert_eq!(prev_grapheme_col("abc", 0), 0);
    }

    #[test]
    fn a_combining_accent_stays_with_its_base_char() {
        // "e" + U+0301 COMBINING ACUTE ACCENT, then "x".
        let line = "e\u{301}x";
        assert_eq!(next_grapheme_col(line, 0), 2);
        assert_eq!(prev_grapheme_col(line, 2), 0);
        assert_eq!(next_grapheme_col(line, 2), 3);
    }

    #[test]
    fn a_zwj_emoji_sequence_is_one_step() {
        // Woman, ZWJ, laptop: three chars, one grapheme.
        let line = "a\u{1F469}\u{200D}\u{1F4BB}b";
        assert_eq!(next_grapheme_col(line, 1), 4);
        assert_eq!(prev_grapheme_col(line, 4), 1);
    }

    #[test]
    fn a_flag_is_one_step() {
        let line = "\u{1F1EC}\u{1F1E7}";
        assert_eq!(next_grapheme_col(line, 0), 2);
        assert_eq!(prev_grapheme_col(line, 2), 0);
    }

    #[test]
    fn a_column_inside_a_cluster_steps_to_its_edges() {
        let line = "e\u{301}x";
        assert_eq!(next_grapheme_col(line, 1), 2);
        assert_eq!(prev_grapheme_col(line, 1), 0);
    }
}
