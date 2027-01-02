//! [`RopeBuffer`]: the [`TextBuffer`] implementation [`crate::Document`]
//! stores its content in — a `ropey::Rope` rather than the reference
//! [`VecBuffer`](quadraui_text::VecBuffer), so a multi-megabyte document
//! inserts/deletes in sublinear time instead of reallocating a `Vec<String>`
//! line.
//!
//! `ropey::Rope::line` can't always hand back a borrowed `&str`: a line may
//! span more than one of the rope's internal chunks, in which case it has
//! to be assembled into an owned `String`. [`TextBuffer::line`] accounts for
//! this by returning `Cow<'_, str>`, borrowed when the line happens to sit
//! in one chunk and owned otherwise.

use std::borrow::Cow;

use quadraui_text::{Edit, EditError, Pos, Range, TextBuffer};
use ropey::Rope;

/// A [`TextBuffer`] backed by a `ropey::Rope`.
#[derive(Debug, Clone, PartialEq)]
pub struct RopeBuffer {
    rope: Rope,
}

impl RopeBuffer {
    /// An empty buffer: one empty line.
    pub fn new() -> Self {
        Self { rope: Rope::new() }
    }

    /// Builds a buffer from `text`.
    pub fn from_text(text: &str) -> Self {
        Self {
            rope: Rope::from_str(text),
        }
    }

    /// The char length of line `index`, not counting its line terminator —
    /// the rope-native equivalent of [`TextBuffer::line_len`]'s default
    /// impl, without allocating a line [`Cow`] just to count its chars.
    fn line_char_len(&self, index: usize) -> usize {
        let Some((start, end)) = self.line_char_bounds(index) else {
            return 0;
        };
        end - start - self.terminator_len(start, end)
    }

    /// The rope's lines from `index` on, each *including* its line
    /// terminator (`ropey::Rope::lines_at`'s convention). One descent to
    /// `index`, then amortised `O(1)` per line — what a caller reading a
    /// run of consecutive lines wants instead of [`TextBuffer::line`]'s
    /// several descents per line. `index` is clamped to the line count.
    pub(crate) fn lines_at(&self, index: usize) -> ropey::iter::Lines<'_> {
        self.rope.lines_at(index.min(self.rope.len_lines()))
    }

    /// `[start, end)` char bounds of line `index` in the rope, *including*
    /// its line terminator (if any) — `ropey::Rope::line`'s own convention.
    /// `None` if `index` doesn't exist.
    fn line_char_bounds(&self, index: usize) -> Option<(usize, usize)> {
        if index >= self.rope.len_lines() {
            return None;
        }
        let start = self.rope.line_to_char(index);
        let end = if index + 1 < self.rope.len_lines() {
            self.rope.line_to_char(index + 1)
        } else {
            self.rope.len_chars()
        };
        Some((start, end))
    }

    /// Length in chars of whichever line terminator (`"\n"`, `"\r\n"`, or
    /// none) sits at the end of char range `[start, end)`.
    fn terminator_len(&self, start: usize, end: usize) -> usize {
        if end == start {
            return 0;
        }
        if self.rope.char(end - 1) != '\n' {
            return 0;
        }
        if end - 1 > start && self.rope.char(end - 2) == '\r' {
            2
        } else {
            1
        }
    }

    /// The absolute char index of `pos`, or `None` if `pos` names a line
    /// that doesn't exist or a column past the end of its line (a column
    /// *equal to* the line's char length is valid — the one-past-the-end
    /// position used to insert at end of line).
    fn char_idx_for(&self, pos: Pos) -> Option<usize> {
        let (start, end) = self.line_char_bounds(pos.line)?;
        let len = end - start - self.terminator_len(start, end);
        if pos.col > len {
            return None;
        }
        Some(start + pos.col)
    }

    fn insert(&mut self, pos: Pos, text: &str) -> Result<(), EditError> {
        let idx = self
            .char_idx_for(pos)
            .ok_or(EditError::PosOutOfBounds(pos))?;
        self.rope.insert(idx, text);
        Ok(())
    }

    fn delete(&mut self, range: Range) -> Result<(), EditError> {
        let start = self
            .char_idx_for(range.start)
            .ok_or(EditError::RangeOutOfBounds(range))?;
        let end = self
            .char_idx_for(range.end)
            .ok_or(EditError::RangeOutOfBounds(range))?;
        self.rope.remove(start..end);
        Ok(())
    }
}

impl Default for RopeBuffer {
    fn default() -> Self {
        Self::new()
    }
}

// Only `crate::document::feed_syntax_edits` (behind the `syntax` feature)
// reads a rope this way today; every other `RopeBuffer` consumer goes
// through `TextBuffer`.
#[cfg(feature = "syntax")]
impl RopeBuffer {
    /// Total byte length of the buffer's content — `O(1)`, maintained by
    /// the rope itself, unlike [`TextBuffer::text`]'s default `.len()`
    /// which would first have to assemble the whole text. The byte
    /// length tree-sitter's `parse_with` chunked-input callback contract
    /// needs to know when to stop (see [`Self::chunk_at_byte`]).
    pub(crate) fn len_bytes(&self) -> usize {
        self.rope.len_bytes()
    }

    /// A chunk of text starting at byte offset `byte_idx`, read straight
    /// off the rope's own internal storage — the shape tree-sitter's
    /// `parse_with` chunked-input callback wants, with no upfront
    /// whole-document copy. `crate::Document` feeds this directly to
    /// `quadraui_syntax::Syntax::reparse_with_edits_from_chunks` for
    /// undo/redo, instead of handing it a `String` already assembled by
    /// [`TextBuffer::text`]. Empty at or past the end of the text.
    pub(crate) fn chunk_at_byte(&self, byte_idx: usize) -> &str {
        if byte_idx >= self.rope.len_bytes() {
            return "";
        }
        let (chunk, chunk_byte_idx, _, _) = self.rope.chunk_at_byte(byte_idx);
        &chunk[byte_idx - chunk_byte_idx..]
    }
}

impl TextBuffer for RopeBuffer {
    fn line_count(&self) -> usize {
        self.rope.len_lines().max(1)
    }

    fn line(&self, index: usize) -> Option<Cow<'_, str>> {
        let (start, end) = self.line_char_bounds(index)?;
        let end = end - self.terminator_len(start, end);
        let slice = self.rope.slice(start..end);
        match slice.as_str() {
            Some(s) => Some(Cow::Borrowed(s)),
            None => Some(Cow::Owned(slice.chars().collect())),
        }
    }

    fn line_len(&self, index: usize) -> usize {
        self.line_char_len(index)
    }

    fn apply(&mut self, edit: Edit) -> Result<(), EditError> {
        match edit {
            Edit::Insert { pos, text } => self.insert(pos, &text),
            Edit::Delete { range } => self.delete(range),
            // `Edit` is `#[non_exhaustive]`: a variant added upstream that
            // this buffer hasn't been taught yet. Leaving the buffer
            // untouched keeps a build running against a newer `Edit`
            // producer usable rather than crashing the whole process on an
            // edit kind it simply doesn't know how to apply yet.
            _ => Self::unsupported_edit(),
        }
    }
}

impl RopeBuffer {
    /// What [`TextBuffer::apply`] does for an [`Edit`] variant this buffer
    /// doesn't recognise — split out so the fallback's own behaviour (a
    /// no-op success, not a panic) is unit-testable without needing an
    /// actual unknown variant to construct, which `Edit` being
    /// `#[non_exhaustive]` makes impossible from outside its crate.
    fn unsupported_edit() -> Result<(), EditError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_text_round_trips_through_text() {
        let buf = RopeBuffer::from_text("hello\nworld");
        assert_eq!(buf.line_count(), 2);
        assert_eq!(buf.line(0).as_deref(), Some("hello"));
        assert_eq!(buf.line(1).as_deref(), Some("world"));
        assert_eq!(buf.text(), "hello\nworld");
    }

    #[test]
    fn empty_text_is_one_empty_line() {
        let buf = RopeBuffer::from_text("");
        assert_eq!(buf.line_count(), 1);
        assert_eq!(buf.line(0).as_deref(), Some(""));
    }

    #[test]
    fn trailing_newline_adds_an_empty_last_line() {
        let buf = RopeBuffer::from_text("a\nb\n");
        assert_eq!(buf.line_count(), 3);
        assert_eq!(buf.line(2).as_deref(), Some(""));
    }

    #[test]
    fn insert_within_a_line() {
        let mut buf = RopeBuffer::from_text("helloworld");
        buf.apply(Edit::insert(Pos::new(0, 5), " ")).unwrap();
        assert_eq!(buf.line(0).as_deref(), Some("hello world"));
    }

    #[test]
    fn insert_splits_a_line_on_embedded_newline() {
        let mut buf = RopeBuffer::from_text("helloworld");
        buf.apply(Edit::insert(Pos::new(0, 5), "\n")).unwrap();
        assert_eq!(buf.line_count(), 2);
        assert_eq!(buf.line(0).as_deref(), Some("hello"));
        assert_eq!(buf.line(1).as_deref(), Some("world"));
    }

    #[test]
    fn insert_multiline_block() {
        let mut buf = RopeBuffer::from_text("ad");
        buf.apply(Edit::insert(Pos::new(0, 1), "b\nc")).unwrap();
        assert_eq!(buf.text(), "ab\ncd");
    }

    #[test]
    fn insert_out_of_bounds_errs_without_mutating() {
        let mut buf = RopeBuffer::from_text("hi");
        let before = buf.clone();
        let err = buf.apply(Edit::insert(Pos::new(0, 99), "x"));
        assert_eq!(err, Err(EditError::PosOutOfBounds(Pos::new(0, 99))));
        assert_eq!(buf, before);
    }

    /// `Edit` is `#[non_exhaustive]`, so a real unknown variant can't be
    /// constructed from this crate to drive `apply`'s wildcard arm
    /// directly; this pins the fallback it delegates to instead — a no-op
    /// success for an `Edit` variant this buffer hasn't been taught yet,
    /// rather than a panic.
    #[test]
    fn unsupported_edit_variant_is_a_no_op_not_a_panic() {
        assert_eq!(RopeBuffer::unsupported_edit(), Ok(()));
    }

    #[test]
    fn delete_within_a_line() {
        let mut buf = RopeBuffer::from_text("hello world");
        buf.apply(Edit::delete(Range::new(Pos::new(0, 5), Pos::new(0, 11))))
            .unwrap();
        assert_eq!(buf.line(0).as_deref(), Some("hello"));
    }

    #[test]
    fn delete_merges_across_lines() {
        let mut buf = RopeBuffer::from_text("hello\nworld");
        buf.apply(Edit::delete(Range::new(Pos::new(0, 5), Pos::new(1, 0))))
            .unwrap();
        assert_eq!(buf.text(), "helloworld");
        assert_eq!(buf.line_count(), 1);
    }

    #[test]
    fn delete_out_of_bounds_errs_without_mutating() {
        let mut buf = RopeBuffer::from_text("hi");
        let before = buf.clone();
        let range = Range::new(Pos::new(5, 0), Pos::new(5, 1));
        let err = buf.apply(Edit::delete(range));
        assert_eq!(err, Err(EditError::RangeOutOfBounds(range)));
        assert_eq!(buf, before);
    }

    #[test]
    fn multibyte_columns_stay_char_indexed() {
        let mut buf = RopeBuffer::from_text("héllo");
        buf.apply(Edit::insert(Pos::new(0, 2), "X")).unwrap();
        assert_eq!(buf.line(0).as_deref(), Some("héXllo"));
    }

    /// `ropey`'s default features (`unicode_lines`, which pulls in
    /// `cr_lines`) treat a lone `\r`, `\x0B`, `\x0C`, U+0085, U+2028 and
    /// U+2029 as line breaks on top of `\n`/`\r\n`. This crate disables
    /// those (`default-features = false`) so the rope agrees with
    /// [`TextBuffer::line`]'s own `terminator_len`, with `MarkSet` (which
    /// splits only on `'\n'`) and with `quadraui-syntax`: a form feed is
    /// just a character in the line that contains it, not a line break.
    #[test]
    fn form_feed_is_not_a_line_break() {
        let buf = RopeBuffer::from_text("a\x0Cb");
        assert_eq!(buf.line_count(), 1);
        assert_eq!(buf.line(0).as_deref(), Some("a\x0Cb"));
        assert_eq!(buf.text(), "a\x0Cb");
    }

    /// A lone `\r` (not followed by `\n`) is likewise not a line break —
    /// only `\n` and `\r\n` are, matching `terminator_len`.
    #[test]
    fn lone_carriage_return_is_not_a_line_break() {
        let buf = RopeBuffer::from_text("a\rb");
        assert_eq!(buf.line_count(), 1);
        assert_eq!(buf.line(0).as_deref(), Some("a\rb"));
        assert_eq!(buf.text(), "a\rb");
    }

    /// A line long/chunked enough to exercise `RopeSlice::as_str()`
    /// returning `None` (the owned-`Cow` path) rather than the common
    /// single-chunk case every other test above takes.
    #[test]
    fn long_line_assembled_across_chunks_still_reads_back_whole() {
        let line: String = "word ".repeat(2000);
        let mut buf = RopeBuffer::from_text(&line);
        // Insert in the middle to force at least one chunk split, then
        // read the line back whole.
        buf.apply(Edit::insert(Pos::new(0, 3000), "MARK")).unwrap();
        let got = buf.line(0).unwrap();
        assert!(got.contains("MARK"));
        assert_eq!(got.chars().count(), line.chars().count() + 4);
    }

    /// `chunk_at_byte` draining from `0` must reassemble exactly the same
    /// text [`TextBuffer::text`] reports, across a buffer long/chunked
    /// enough that no single `ropey` chunk covers it whole.
    #[cfg(feature = "syntax")]
    #[test]
    fn chunk_at_byte_drains_to_the_same_text_as_a_long_chunked_buffer() {
        let line: String = "word ".repeat(2000);
        let mut buf = RopeBuffer::from_text(&line);
        buf.apply(Edit::insert(Pos::new(0, 3000), "MARK")).unwrap();
        let want = buf.text();
        assert_eq!(buf.len_bytes(), want.len());

        let mut assembled = String::with_capacity(want.len());
        let mut i = 0;
        while i < buf.len_bytes() {
            let chunk = buf.chunk_at_byte(i);
            assert!(!chunk.is_empty(), "no progress at byte {i}");
            assembled.push_str(chunk);
            i += chunk.len();
        }
        assert_eq!(assembled, want);
    }

    #[cfg(feature = "syntax")]
    #[test]
    fn chunk_at_byte_is_empty_at_and_past_the_end() {
        let buf = RopeBuffer::from_text("hi");
        assert_eq!(buf.chunk_at_byte(2), "");
        assert_eq!(buf.chunk_at_byte(99), "");
    }

    #[cfg(feature = "syntax")]
    #[test]
    fn len_bytes_matches_the_utf8_byte_length_of_the_text() {
        let buf = RopeBuffer::from_text("héllo\n字");
        assert_eq!(buf.len_bytes(), buf.text().len());
    }
}
