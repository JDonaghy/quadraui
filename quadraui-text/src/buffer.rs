//! The read/write seam every editor layer programs against, independent of
//! how text is actually stored (`Vec<String>` for the reference
//! implementation and tests, a rope for a real editor core).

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
    fn line(&self, index: usize) -> Option<&str>;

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
            .map(|i| self.line(i).unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n")
    }
}
