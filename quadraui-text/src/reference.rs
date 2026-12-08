//! Reference [`TextBuffer`] over `Vec<String>` — one line per entry, no
//! trailing newlines stored. Used by this crate's own tests/doc examples
//! and by any consumer that just wants a working buffer without pulling in
//! a rope crate.

use std::borrow::Cow;

use crate::buffer::TextBuffer;
use crate::edit::{Edit, EditError};
use crate::pos::{Pos, Range};

/// A simple, non-optimised [`TextBuffer`] backed by one `String` per line.
///
/// Every operation is `O(line length)` or `O(buffer length)` — fine for
/// tests and small documents, not meant for a production editor core's
/// backing store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VecBuffer {
    lines: Vec<String>,
}

impl VecBuffer {
    /// An empty buffer: one empty line.
    pub fn new() -> Self {
        Self {
            lines: vec![String::new()],
        }
    }

    /// Builds a buffer from `text`, splitting on `\n`. An empty string
    /// still produces one empty line, matching [`TextBuffer::line_count`]'s
    /// own "always `>= 1`" contract.
    pub fn from_text(text: &str) -> Self {
        if text.is_empty() {
            return Self::new();
        }
        Self {
            lines: text.split('\n').map(str::to_string).collect(),
        }
    }
}

impl Default for VecBuffer {
    fn default() -> Self {
        Self::new()
    }
}

/// Byte offset of the start of the `col`-th `char` in `line`, or `line`'s
/// byte length if `col` is at or past its `char` count (the common "insert
/// at end of line" case).
fn char_byte_offset(line: &str, col: usize) -> usize {
    line.char_indices()
        .nth(col)
        .map_or(line.len(), |(byte, _)| byte)
}

impl TextBuffer for VecBuffer {
    fn line_count(&self) -> usize {
        self.lines.len()
    }

    fn line(&self, index: usize) -> Option<Cow<'_, str>> {
        self.lines.get(index).map(|s| Cow::Borrowed(s.as_str()))
    }

    fn apply(&mut self, edit: Edit) -> Result<(), EditError> {
        match edit {
            Edit::Insert { pos, text } => self.insert(pos, &text),
            Edit::Delete { range } => self.delete(range),
        }
    }
}

impl VecBuffer {
    fn insert(&mut self, pos: Pos, text: &str) -> Result<(), EditError> {
        let line = self
            .lines
            .get(pos.line)
            .ok_or(EditError::PosOutOfBounds(pos))?;
        if pos.col > line.chars().count() {
            return Err(EditError::PosOutOfBounds(pos));
        }
        let byte_off = char_byte_offset(line, pos.col);
        let before = line[..byte_off].to_string();
        let after = line[byte_off..].to_string();

        let parts: Vec<&str> = text.split('\n').collect();
        if parts.len() == 1 {
            let mut new_line = before;
            new_line.push_str(text);
            new_line.push_str(&after);
            self.lines[pos.line] = new_line;
        } else {
            let last = parts.len() - 1;
            let mut block = Vec::with_capacity(parts.len());
            block.push(format!("{before}{}", parts[0]));
            block.extend(parts[1..last].iter().map(|p| p.to_string()));
            block.push(format!("{}{after}", parts[last]));
            self.lines.splice(pos.line..=pos.line, block);
        }
        Ok(())
    }

    fn delete(&mut self, range: Range) -> Result<(), EditError> {
        let Range { start, end } = range;
        let start_line = self
            .lines
            .get(start.line)
            .ok_or(EditError::RangeOutOfBounds(range))?;
        if start.col > start_line.chars().count() {
            return Err(EditError::RangeOutOfBounds(range));
        }
        let end_line = self
            .lines
            .get(end.line)
            .ok_or(EditError::RangeOutOfBounds(range))?;
        if end.col > end_line.chars().count() {
            return Err(EditError::RangeOutOfBounds(range));
        }

        if start.line == end.line {
            let line = &self.lines[start.line];
            let a = char_byte_offset(line, start.col);
            let b = char_byte_offset(line, end.col);
            let mut new_line = line[..a].to_string();
            new_line.push_str(&line[b..]);
            self.lines[start.line] = new_line;
        } else {
            let a = char_byte_offset(&self.lines[start.line], start.col);
            let prefix = self.lines[start.line][..a].to_string();
            let b = char_byte_offset(&self.lines[end.line], end.col);
            let suffix = self.lines[end.line][b..].to_string();
            self.lines
                .splice(start.line..=end.line, [format!("{prefix}{suffix}")]);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_text_round_trips_through_text() {
        let buf = VecBuffer::from_text("hello\nworld");
        assert_eq!(buf.line_count(), 2);
        assert_eq!(buf.line(0).as_deref(), Some("hello"));
        assert_eq!(buf.line(1).as_deref(), Some("world"));
        assert_eq!(buf.text(), "hello\nworld");
    }

    #[test]
    fn empty_text_is_one_empty_line() {
        let buf = VecBuffer::from_text("");
        assert_eq!(buf.line_count(), 1);
        assert_eq!(buf.line(0).as_deref(), Some(""));
    }

    #[test]
    fn insert_within_a_line() {
        let mut buf = VecBuffer::from_text("helloworld");
        buf.apply(Edit::insert(Pos::new(0, 5), " ")).unwrap();
        assert_eq!(buf.line(0).as_deref(), Some("hello world"));
    }

    #[test]
    fn insert_splits_a_line_on_embedded_newline() {
        let mut buf = VecBuffer::from_text("helloworld");
        buf.apply(Edit::insert(Pos::new(0, 5), "\n")).unwrap();
        assert_eq!(buf.line_count(), 2);
        assert_eq!(buf.line(0).as_deref(), Some("hello"));
        assert_eq!(buf.line(1).as_deref(), Some("world"));
    }

    #[test]
    fn insert_multiline_block() {
        let mut buf = VecBuffer::from_text("ad");
        buf.apply(Edit::insert(Pos::new(0, 1), "b\nc")).unwrap();
        assert_eq!(buf.text(), "ab\ncd");
    }

    #[test]
    fn insert_out_of_bounds_errs_without_mutating() {
        let mut buf = VecBuffer::from_text("hi");
        let before = buf.clone();
        let err = buf.apply(Edit::insert(Pos::new(0, 99), "x"));
        assert_eq!(err, Err(EditError::PosOutOfBounds(Pos::new(0, 99))));
        assert_eq!(buf, before);
    }

    #[test]
    fn delete_within_a_line() {
        let mut buf = VecBuffer::from_text("hello world");
        buf.apply(Edit::delete(Range::new(Pos::new(0, 5), Pos::new(0, 11))))
            .unwrap();
        assert_eq!(buf.line(0).as_deref(), Some("hello"));
    }

    #[test]
    fn delete_merges_across_lines() {
        let mut buf = VecBuffer::from_text("hello\nworld");
        buf.apply(Edit::delete(Range::new(Pos::new(0, 5), Pos::new(1, 0))))
            .unwrap();
        assert_eq!(buf.text(), "helloworld");
        assert_eq!(buf.line_count(), 1);
    }

    #[test]
    fn delete_out_of_bounds_errs_without_mutating() {
        let mut buf = VecBuffer::from_text("hi");
        let before = buf.clone();
        let range = Range::new(Pos::new(5, 0), Pos::new(5, 1));
        let err = buf.apply(Edit::delete(range));
        assert_eq!(err, Err(EditError::RangeOutOfBounds(range)));
        assert_eq!(buf, before);
    }

    #[test]
    fn multibyte_columns_stay_char_indexed() {
        let mut buf = VecBuffer::from_text("héllo");
        // Column 2 is between 'é' and 'l', not mid-codepoint.
        buf.apply(Edit::insert(Pos::new(0, 2), "X")).unwrap();
        assert_eq!(buf.line(0).as_deref(), Some("héXllo"));
    }
}
