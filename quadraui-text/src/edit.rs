//! The buffer mutation primitive every editor layer produces and
//! [`TextBuffer::apply`] consumes.

use std::fmt;

use crate::pos::{Pos, Range};

/// A single buffer mutation.
///
/// `#[non_exhaustive]`: a future variant (e.g. a combined replace) must not
/// be a breaking change for a `match` that already has a wildcard arm.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Edit {
    /// Inserts `text` at `pos`, shifting everything at or after `pos`
    /// forward. `text` may itself contain `\n`, splitting the line at
    /// `pos` across multiple lines.
    Insert { pos: Pos, text: String },
    /// Deletes everything in `range`.
    Delete { range: Range },
}

impl Edit {
    pub fn insert(pos: Pos, text: impl Into<String>) -> Self {
        Self::Insert {
            pos,
            text: text.into(),
        }
    }

    pub fn delete(range: Range) -> Self {
        Self::Delete { range }
    }

    /// `pos`'s position after this edit is applied — the single positional
    /// algorithm every editor layer built on this crate shifts a stored
    /// position by (a mark, a selection, a decoration's range end): a
    /// position strictly before the edit is untouched, one at or after it
    /// moves by the edit's size, and one a `Delete` range cuts through
    /// collapses to the deletion's start.
    pub fn shift_pos(&self, pos: Pos) -> Pos {
        match self {
            Edit::Insert { pos: at, text } => shift_pos_for_insert(pos, *at, text),
            Edit::Delete { range } => shift_pos_for_delete(pos, *range),
        }
    }
}

/// `pos`'s position after inserting `text` at `at`.
fn shift_pos_for_insert(pos: Pos, at: Pos, text: &str) -> Pos {
    if pos < at {
        return pos;
    }
    let mut parts = text.split('\n');
    let first_len = parts.next().map_or(0, |s| s.chars().count());
    let mut added_lines = 0usize;
    let mut last_len = first_len;
    for part in parts {
        added_lines += 1;
        last_len = part.chars().count();
    }
    if pos.line == at.line {
        if added_lines == 0 {
            Pos::new(pos.line, pos.col + first_len)
        } else {
            Pos::new(pos.line + added_lines, last_len + (pos.col - at.col))
        }
    } else {
        Pos::new(pos.line + added_lines, pos.col)
    }
}

/// `pos`'s position after deleting `range`. A position strictly inside
/// `range` collapses to `range.start`.
fn shift_pos_for_delete(pos: Pos, range: Range) -> Pos {
    let Range { start, end } = range;
    if pos <= start {
        return pos;
    }
    if pos < end {
        return start;
    }
    if pos.line > end.line {
        Pos::new(pos.line - (end.line - start.line), pos.col)
    } else {
        Pos::new(start.line, start.col + (pos.col - end.col))
    }
}

/// An [`Edit`] that could not be applied because it names a [`Pos`] or
/// [`Range`] outside the buffer's current content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum EditError {
    PosOutOfBounds(Pos),
    RangeOutOfBounds(Range),
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EditError::PosOutOfBounds(pos) => write!(f, "position {pos} is out of bounds"),
            EditError::RangeOutOfBounds(range) => {
                write!(f, "range {}..{} is out of bounds", range.start, range.end)
            }
        }
    }
}

impl std::error::Error for EditError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constructors_build_expected_variants() {
        let pos = Pos::new(0, 0);
        assert_eq!(
            Edit::insert(pos, "hi"),
            Edit::Insert {
                pos,
                text: "hi".to_string()
            }
        );
        let range = Range::at(pos);
        assert_eq!(Edit::delete(range), Edit::Delete { range });
    }

    #[test]
    fn error_display_is_human_readable() {
        let err = EditError::PosOutOfBounds(Pos::new(2, 3));
        assert_eq!(err.to_string(), "position 2:3 is out of bounds");
    }

    #[test]
    fn shift_pos_moves_a_position_after_an_insert_on_its_line() {
        let edit = Edit::insert(Pos::new(0, 2), "ab");
        assert_eq!(edit.shift_pos(Pos::new(0, 5)), Pos::new(0, 7));
    }

    #[test]
    fn shift_pos_leaves_a_position_before_an_insert_untouched() {
        let edit = Edit::insert(Pos::new(0, 10), "ab");
        assert_eq!(edit.shift_pos(Pos::new(0, 2)), Pos::new(0, 2));
    }

    #[test]
    fn shift_pos_moves_a_later_line_down_for_a_multiline_insert() {
        let edit = Edit::insert(Pos::new(0, 0), "a\nb\n");
        assert_eq!(edit.shift_pos(Pos::new(2, 0)), Pos::new(4, 0));
    }

    #[test]
    fn shift_pos_collapses_a_position_inside_a_deleted_range() {
        let edit = Edit::delete(Range::new(Pos::new(0, 2), Pos::new(0, 20)));
        assert_eq!(edit.shift_pos(Pos::new(0, 5)), Pos::new(0, 2));
    }

    #[test]
    fn shift_pos_shifts_a_position_after_a_delete_left() {
        let edit = Edit::delete(Range::new(Pos::new(0, 0), Pos::new(0, 5)));
        assert_eq!(edit.shift_pos(Pos::new(0, 10)), Pos::new(0, 5));
    }
}
