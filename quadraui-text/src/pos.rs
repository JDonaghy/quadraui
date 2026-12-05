//! Position and range types shared by every editor layer built on this
//! crate.

use std::fmt;

/// A location in a [`TextBuffer`](crate::TextBuffer): a zero-based line
/// index and a zero-based column counted in `char`s (not bytes) from the
/// start of that line.
///
/// Counting columns in `char`s rather than bytes keeps every editor layer
/// built on this crate (vim engine, VS Code keymap, editor core) agreeing
/// on the same position for multi-byte text without each re-deriving a
/// UTF-8-safe offset independently.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Pos {
    pub line: usize,
    pub col: usize,
}

impl Pos {
    pub const fn new(line: usize, col: usize) -> Self {
        Self { line, col }
    }
}

impl fmt::Display for Pos {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.line, self.col)
    }
}

impl From<(usize, usize)> for Pos {
    fn from((line, col): (usize, usize)) -> Self {
        Self::new(line, col)
    }
}

/// A span between two [`Pos`]itions, always stored with `start <= end`.
///
/// [`Range::new`] normalises its two arguments into that order, so a range
/// built from a [`Selection`](crate::Selection)'s `anchor`/`head` (which may
/// point either direction) is always forward-ordered for buffer operations
/// like [`Edit::Delete`](crate::Edit::Delete).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Range {
    pub start: Pos,
    pub end: Pos,
}

impl Range {
    /// Builds a range from two positions in either order, normalising so
    /// `start <= end`.
    pub fn new(a: Pos, b: Pos) -> Self {
        if a <= b {
            Self { start: a, end: b }
        } else {
            Self { start: b, end: a }
        }
    }

    /// A zero-width range at `pos` — the range of a collapsed selection.
    pub const fn at(pos: Pos) -> Self {
        Self {
            start: pos,
            end: pos,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }

    /// Whether `pos` falls within `[start, end)`.
    pub fn contains(&self, pos: Pos) -> bool {
        self.start <= pos && pos < self.end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pos_orders_by_line_then_col() {
        assert!(Pos::new(0, 5) < Pos::new(1, 0));
        assert!(Pos::new(2, 1) < Pos::new(2, 3));
        assert_eq!(Pos::new(1, 2), Pos::new(1, 2));
    }

    #[test]
    fn range_new_normalises_order() {
        let a = Pos::new(3, 0);
        let b = Pos::new(1, 0);
        let r = Range::new(a, b);
        assert_eq!(r.start, b);
        assert_eq!(r.end, a);
    }

    #[test]
    fn range_contains_is_half_open() {
        let r = Range::new(Pos::new(0, 2), Pos::new(0, 5));
        assert!(!r.contains(Pos::new(0, 1)));
        assert!(r.contains(Pos::new(0, 2)));
        assert!(r.contains(Pos::new(0, 4)));
        assert!(!r.contains(Pos::new(0, 5)));
    }

    #[test]
    fn range_at_is_empty() {
        let r = Range::at(Pos::new(2, 2));
        assert!(r.is_empty());
    }
}
