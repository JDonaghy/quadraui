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
}
