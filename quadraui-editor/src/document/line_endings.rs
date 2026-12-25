//! A file's on-disk shape that the editing model normalises away: its text
//! encoding (UTF-8 with or without a BOM, UTF-16 in either byte order) and
//! the terminator of every line (`"\n"`, `"\r\n"` or a lone `"\r"`).
//!
//! [`crate::Document`]'s rope only ever holds `"\n"` line breaks — the
//! normalised view [`crate::Document::text`] returns and every keymap, mark
//! and syntax tree indexes into. [`LineEndings`] is the side table that
//! remembers which terminator each of those `"\n"`s stands for, kept in step
//! with every [`Edit`] the document applies, so
//! [`crate::Document::to_bytes`] writes back exactly the bytes
//! [`crate::Document::from_bytes`] read, apart from the lines actually
//! edited.
//!
//! Final-newline presence needs no field of its own: a file ending in a
//! terminator decodes to a text whose last line is empty, and that last
//! break's terminator sits in [`LineEndings`] like any other.
//!
//! [`decode`]/[`encode`] are the free-standing byte codec the document is
//! built on, usable without a [`crate::Document`].

use std::fmt;

use quadraui_text::Edit;

/// A file's text encoding, detected from its leading bytes (a BOM) or
/// assumed. UTF-8 with or without a byte-order mark, and UTF-16 in either
/// byte order (always BOM-prefixed — [`decode`] never guesses UTF-16
/// without one).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Encoding {
    /// No BOM. The default for a new document, and what any file without a
    /// recognised BOM is assumed to be.
    #[default]
    Utf8,
    /// `EF BB BF` led the file; preserved on save.
    Utf8Bom,
    /// `FF FE` led the file.
    Utf16Le,
    /// `FE FF` led the file.
    Utf16Be,
}

impl Encoding {
    /// A short human-readable label, e.g. for a status bar.
    pub fn label(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf8Bom => "UTF-8 BOM",
            Encoding::Utf16Le => "UTF-16 LE",
            Encoding::Utf16Be => "UTF-16 BE",
        }
    }
}

impl fmt::Display for Encoding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

const UTF8_BOM: [u8; 3] = [0xEF, 0xBB, 0xBF];
const UTF16LE_BOM: [u8; 2] = [0xFF, 0xFE];
const UTF16BE_BOM: [u8; 2] = [0xFE, 0xFF];

/// One line's terminator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineEnding {
    Crlf,
    Lf,
    Cr,
}

impl LineEnding {
    /// `"\r\n"`, `"\n"` or `"\r"` — the literal text this ending writes.
    pub fn as_str(self) -> &'static str {
        match self {
            LineEnding::Crlf => "\r\n",
            LineEnding::Lf => "\n",
            LineEnding::Cr => "\r",
        }
    }

    /// A short human-readable label, e.g. for a status bar.
    pub fn label(self) -> &'static str {
        match self {
            LineEnding::Crlf => "CRLF",
            LineEnding::Lf => "LF",
            LineEnding::Cr => "CR",
        }
    }

    /// A new document's ending: CRLF on Windows, LF everywhere else.
    pub fn default_for_platform() -> Self {
        if cfg!(windows) {
            LineEnding::Crlf
        } else {
            LineEnding::Lf
        }
    }

    /// The next ending in a click-to-convert cycle: CRLF → LF → CR → CRLF.
    pub fn next(self) -> Self {
        match self {
            LineEnding::Crlf => LineEnding::Lf,
            LineEnding::Lf => LineEnding::Cr,
            LineEnding::Cr => LineEnding::Crlf,
        }
    }
}

impl fmt::Display for LineEnding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// A document's line endings at a glance: uniform (one of the three kinds),
/// or a mix of more than one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEndingSummary {
    Crlf,
    Lf,
    Cr,
    Mixed,
}

impl LineEndingSummary {
    /// A short human-readable label, e.g. for a status bar.
    pub fn label(self) -> &'static str {
        match self {
            LineEndingSummary::Crlf => "CRLF",
            LineEndingSummary::Lf => "LF",
            LineEndingSummary::Cr => "CR",
            LineEndingSummary::Mixed => "Mixed",
        }
    }
}

impl fmt::Display for LineEndingSummary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

impl From<LineEnding> for LineEndingSummary {
    fn from(ending: LineEnding) -> Self {
        match ending {
            LineEnding::Crlf => LineEndingSummary::Crlf,
            LineEnding::Lf => LineEndingSummary::Lf,
            LineEnding::Cr => LineEndingSummary::Cr,
        }
    }
}

/// The terminator of every line break in a `"\n"`-normalised text, plus
/// the ending a newly inserted break gets.
///
/// Entry `i` is the terminator after line `i`, so a text of `n` lines has
/// `n - 1` entries. Stored run-length encoded: a uniform file is one run
/// however long it is, which keeps the per-undo-step clone a
/// [`crate::Document`] snapshot takes O(runs) rather than O(lines).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineEndings {
    default: LineEnding,
    /// `(ending, count)` runs, every count `> 0`, no two adjacent runs with
    /// the same ending — the canonical form derived `PartialEq` relies on.
    runs: Vec<(LineEnding, usize)>,
    len: usize,
}

impl Default for LineEndings {
    fn default() -> Self {
        Self::new_for_platform()
    }
}

impl LineEndings {
    /// No line breaks yet; new ones get the platform's default ending.
    pub fn new_for_platform() -> Self {
        Self::from_parts(LineEnding::default_for_platform(), Vec::new())
    }

    /// `default` is what newly inserted breaks get, `observed` is each
    /// existing break's terminator, in order.
    pub fn from_parts(default: LineEnding, observed: Vec<LineEnding>) -> Self {
        let mut endings = Self {
            default,
            runs: Vec::new(),
            len: 0,
        };
        endings.splice(0, 0, &observed);
        endings
    }

    /// The ending a newly inserted line break gets.
    pub fn default_ending(&self) -> LineEnding {
        self.default
    }

    /// Changes the ending newly inserted breaks get, leaving every existing
    /// break as it is.
    pub fn set_default_ending(&mut self, ending: LineEnding) {
        self.default = ending;
    }

    /// Number of line breaks tracked.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether there are no line breaks at all (a one-line text).
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The terminator after line `index`, or `None` if `index` is the last
    /// line (or past it).
    pub fn get(&self, index: usize) -> Option<LineEnding> {
        let mut remaining = index;
        for &(ending, count) in &self.runs {
            if remaining < count {
                return Some(ending);
            }
            remaining -= count;
        }
        None
    }

    /// Every tracked terminator, in order.
    pub fn iter(&self) -> impl Iterator<Item = LineEnding> + '_ {
        self.runs
            .iter()
            .flat_map(|&(ending, count)| std::iter::repeat_n(ending, count))
    }

    /// Every tracked terminator, in order, collected.
    pub fn observed(&self) -> Vec<LineEnding> {
        self.iter().collect()
    }

    /// Uniform if every break (or, with none at all, the default) agrees,
    /// `Mixed` otherwise.
    pub fn summary(&self) -> LineEndingSummary {
        match self.runs.as_slice() {
            [] => self.default.into(),
            [(only, _)] => (*only).into(),
            _ => LineEndingSummary::Mixed,
        }
    }

    /// Converts every break, and the default for new ones, to `ending`.
    pub fn convert_to(&mut self, ending: LineEnding) {
        self.default = ending;
        self.runs.clear();
        if self.len > 0 {
            self.runs.push((ending, self.len));
        }
    }

    /// Shifts the table for `edit`, which has just been applied to the
    /// `"\n"`-normalised text this table describes. `inserted` is the
    /// terminator of each `"\n"` an [`Edit::Insert`] carries, in order
    /// (ignored for a delete).
    ///
    /// An insert at line `L` with `k` breaks splits line `L` into `k + 1`
    /// lines: the new breaks land after lines `L..L+k`, and line `L`'s own
    /// terminator moves to the last of them. A delete from line `a` to line
    /// `b` joins those lines into one, which keeps line `b`'s terminator.
    pub(crate) fn apply_edit(&mut self, edit: &Edit, inserted: &[LineEnding]) {
        match edit {
            Edit::Insert { pos, .. } => self.splice(pos.line, 0, inserted),
            Edit::Delete { range } => {
                let removed = range.end.line.saturating_sub(range.start.line);
                self.splice(range.start.line, removed, &[]);
            }
            _ => {}
        }
    }

    /// Normalises `text` to `"\n"` breaks, returning the terminator each
    /// one stood for: `"\r\n"` and a lone `"\r"` keep their own kind, a bare
    /// `"\n"` gets [`Self::default_ending`]. `None` when `text` holds no
    /// `'\r'` and so is already normalised (the endings are then all the
    /// default, one per `'\n'`).
    pub(crate) fn normalise_inserted(&self, text: &str) -> (Option<String>, Vec<LineEnding>) {
        if !text.contains('\r') {
            let count = text.bytes().filter(|&b| b == b'\n').count();
            return (None, vec![self.default; count]);
        }
        let mut out = String::with_capacity(text.len());
        let mut endings = Vec::new();
        let mut chars = text.chars().peekable();
        while let Some(ch) = chars.next() {
            match ch {
                '\r' if chars.peek() == Some(&'\n') => {
                    chars.next();
                    out.push('\n');
                    endings.push(LineEnding::Crlf);
                }
                '\r' => {
                    out.push('\n');
                    endings.push(LineEnding::Cr);
                }
                '\n' => {
                    out.push('\n');
                    endings.push(self.default);
                }
                other => out.push(other),
            }
        }
        (Some(out), endings)
    }

    /// Replaces the `remove` entries starting at `at` with `insert`. Both
    /// ends are clamped to the table, so a stale index can never panic.
    fn splice(&mut self, at: usize, remove: usize, insert: &[LineEnding]) {
        let at = at.min(self.len);
        let end = at.saturating_add(remove).min(self.len);
        let first = self.split_run_at(at);
        let last = self.split_run_at(end);
        self.runs.drain(first..last);
        let mut fresh: Vec<(LineEnding, usize)> = Vec::new();
        for &ending in insert {
            match fresh.last_mut() {
                Some((prev, count)) if *prev == ending => *count += 1,
                _ => fresh.push((ending, 1)),
            }
        }
        self.runs.splice(first..first, fresh);
        self.len = self.len - (end - at) + insert.len();
        self.merge_runs();
    }

    /// Ensures a run boundary sits at entry `index` (`<= len`), splitting
    /// the run that straddles it, and returns the index of the run that
    /// starts there (`runs.len()` for `index == len`).
    fn split_run_at(&mut self, index: usize) -> usize {
        let mut start = 0;
        for i in 0..self.runs.len() {
            let (ending, count) = self.runs[i];
            if index == start {
                return i;
            }
            if index < start + count {
                let head = index - start;
                self.runs[i].1 = head;
                self.runs.insert(i + 1, (ending, count - head));
                return i + 1;
            }
            start += count;
        }
        self.runs.len()
    }

    fn merge_runs(&mut self) {
        let mut merged: Vec<(LineEnding, usize)> = Vec::with_capacity(self.runs.len());
        for &(ending, count) in &self.runs {
            if count == 0 {
                continue;
            }
            match merged.last_mut() {
                Some((prev, total)) if *prev == ending => *total += count,
                _ => merged.push((ending, count)),
            }
        }
        self.runs = merged;
    }
}

/// Why [`decode`] (or [`crate::Document::from_bytes`]) refused a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    /// The file contains a NUL byte — the "this isn't text" heuristic,
    /// checked before UTF-8 validation so a binary file with coincidentally
    /// valid UTF-8 bytes is still refused.
    NulByte,
    /// The file is not valid UTF-8 (and carried no UTF-16 BOM).
    InvalidUtf8,
    /// The file carried a UTF-16 BOM but its code units don't decode to
    /// valid UTF-16 (odd byte count, or an unpaired surrogate).
    InvalidUtf16,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecodeError::NulByte => write!(f, "file contains a NUL byte and is not text"),
            DecodeError::InvalidUtf8 => write!(f, "file is not valid UTF-8"),
            DecodeError::InvalidUtf16 => write!(f, "file is not valid UTF-16"),
        }
    }
}

impl std::error::Error for DecodeError {}

/// A decoded file: its text (line breaks normalised to `"\n"`), the
/// encoding it was decoded as, and its original per-line endings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedText {
    pub encoding: Encoding,
    pub text: String,
    pub endings: LineEndings,
}

/// Decodes `bytes`: a UTF-16 BOM selects UTF-16 in that byte order, a
/// UTF-8 BOM is stripped and recorded for [`encode`], and anything else is
/// assumed UTF-8.
///
/// # Errors
/// Refuses (rather than guesses) a file with a NUL byte or invalid text —
/// see [`DecodeError`].
pub fn decode(bytes: &[u8]) -> Result<DecodedText, DecodeError> {
    if let Some(body) = bytes.strip_prefix(&UTF16LE_BOM) {
        return decode_utf16(body, Encoding::Utf16Le, u16::from_le_bytes);
    }
    if let Some(body) = bytes.strip_prefix(&UTF16BE_BOM) {
        return decode_utf16(body, Encoding::Utf16Be, u16::from_be_bytes);
    }
    let (encoding, body) = match bytes.strip_prefix(&UTF8_BOM) {
        Some(body) => (Encoding::Utf8Bom, body),
        None => (Encoding::Utf8, bytes),
    };
    if body.contains(&0u8) {
        return Err(DecodeError::NulByte);
    }
    let decoded = std::str::from_utf8(body).map_err(|_| DecodeError::InvalidUtf8)?;
    let (text, endings) = split_line_endings(decoded);
    Ok(DecodedText {
        encoding,
        text,
        endings,
    })
}

fn decode_utf16(
    body: &[u8],
    encoding: Encoding,
    from_bytes: fn([u8; 2]) -> u16,
) -> Result<DecodedText, DecodeError> {
    if !body.len().is_multiple_of(2) {
        return Err(DecodeError::InvalidUtf16);
    }
    let units = body
        .chunks_exact(2)
        .map(|c| from_bytes([c[0], c[1]]))
        .collect::<Vec<u16>>();
    let decoded: String = char::decode_utf16(units)
        .collect::<Result<String, _>>()
        .map_err(|_| DecodeError::InvalidUtf16)?;
    if decoded.contains('\0') {
        return Err(DecodeError::NulByte);
    }
    let (text, endings) = split_line_endings(&decoded);
    Ok(DecodedText {
        encoding,
        text,
        endings,
    })
}

/// Splits `s` into `"\n"`-joined text plus the [`LineEndings`] that
/// restore its exact original breaks: `"\r\n"`, a lone `"\r"` and `"\n"`
/// are all recognised. The default for new breaks is the most common
/// observed ending (the earliest-seen one on a tie), or the platform
/// default when there are none.
pub(crate) fn split_line_endings(s: &str) -> (String, LineEndings) {
    let probe = LineEndings::from_parts(LineEnding::Lf, Vec::new());
    let (normalised, observed) = probe.normalise_inserted(s);
    let text = normalised.unwrap_or_else(|| s.to_string());
    let default = most_common(&observed).unwrap_or_else(LineEnding::default_for_platform);
    (text, LineEndings::from_parts(default, observed))
}

fn most_common(observed: &[LineEnding]) -> Option<LineEnding> {
    let mut best: Option<(LineEnding, usize)> = None;
    let mut seen: Vec<(LineEnding, usize)> = Vec::new();
    for &ending in observed {
        match seen.iter_mut().find(|(e, _)| *e == ending) {
            Some((_, count)) => *count += 1,
            None => seen.push((ending, 1)),
        }
    }
    for (ending, count) in seen {
        if best.is_none_or(|(_, top)| count > top) {
            best = Some((ending, count));
        }
    }
    best.map(|(ending, _)| ending)
}

/// Rejoins `lines` (a `"\n"`-normalised text's lines, in order) using
/// `endings`' per-break terminators. A break `endings` has no entry for
/// gets its default.
pub(crate) fn join_lines<'a>(
    lines: impl Iterator<Item = std::borrow::Cow<'a, str>>,
    endings: &LineEndings,
) -> String {
    let mut out = String::new();
    let mut terminators = endings.iter();
    let mut first = true;
    for line in lines {
        if !first {
            out.push_str(terminators.next().unwrap_or(endings.default).as_str());
        }
        first = false;
        out.push_str(&line);
    }
    out
}

/// Encodes already-rejoined `text` in `encoding`, prefixing its BOM.
pub(crate) fn encode_text(text: &str, encoding: Encoding) -> Vec<u8> {
    match encoding {
        Encoding::Utf8 => text.as_bytes().to_vec(),
        Encoding::Utf8Bom => {
            let mut out = UTF8_BOM.to_vec();
            out.extend_from_slice(text.as_bytes());
            out
        }
        Encoding::Utf16Le => encode_utf16(text, &UTF16LE_BOM, u16::to_le_bytes),
        Encoding::Utf16Be => encode_utf16(text, &UTF16BE_BOM, u16::to_be_bytes),
    }
}

/// Encodes `file` back into bytes: the exact original bytes, for any file
/// [`decode`] produced without modifying `text`/`endings`/`encoding`.
pub fn encode(file: &DecodedText) -> Vec<u8> {
    let joined = join_lines(
        file.text.split('\n').map(std::borrow::Cow::Borrowed),
        &file.endings,
    );
    encode_text(&joined, file.encoding)
}

fn encode_utf16(text: &str, bom: &[u8; 2], to_bytes: fn(u16) -> [u8; 2]) -> Vec<u8> {
    let mut out = bom.to_vec();
    for unit in text.encode_utf16() {
        out.extend_from_slice(&to_bytes(unit));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use quadraui_text::{Pos, Range};

    #[test]
    fn lf_round_trips() {
        let bytes = b"a\nb\nc";
        let decoded = decode(bytes).unwrap();
        assert_eq!(decoded.encoding, Encoding::Utf8);
        assert_eq!(decoded.text, "a\nb\nc");
        assert_eq!(decoded.endings.summary(), LineEndingSummary::Lf);
        assert_eq!(encode(&decoded), bytes);
    }

    #[test]
    fn crlf_round_trips_and_normalises_text_to_lf() {
        let bytes = b"a\r\nb\r\nc";
        let decoded = decode(bytes).unwrap();
        assert_eq!(decoded.text, "a\nb\nc", "the document only ever sees \\n");
        assert_eq!(decoded.endings.summary(), LineEndingSummary::Crlf);
        assert_eq!(encode(&decoded), bytes);
    }

    #[test]
    fn lone_cr_round_trips() {
        let bytes = b"a\rb\rc";
        let decoded = decode(bytes).unwrap();
        assert_eq!(decoded.text, "a\nb\nc");
        assert_eq!(decoded.endings.summary(), LineEndingSummary::Cr);
        assert_eq!(encode(&decoded), bytes);
    }

    #[test]
    fn mixed_endings_round_trip_and_summarise_as_mixed() {
        let bytes = b"a\r\nb\nc\rd";
        let decoded = decode(bytes).unwrap();
        assert_eq!(decoded.text, "a\nb\nc\nd");
        assert_eq!(decoded.endings.summary(), LineEndingSummary::Mixed);
        assert_eq!(encode(&decoded), bytes);
    }

    #[test]
    fn utf8_bom_round_trips_and_is_preserved() {
        let mut bytes = UTF8_BOM.to_vec();
        bytes.extend_from_slice(b"hello\n");
        let decoded = decode(&bytes).unwrap();
        assert_eq!(decoded.encoding, Encoding::Utf8Bom);
        assert_eq!(decoded.text, "hello\n");
        assert_eq!(encode(&decoded), bytes);
    }

    #[test]
    fn utf16_le_round_trips() {
        let mut bytes = UTF16LE_BOM.to_vec();
        for unit in "hi\n".encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        let decoded = decode(&bytes).unwrap();
        assert_eq!(decoded.encoding, Encoding::Utf16Le);
        assert_eq!(decoded.text, "hi\n");
        assert_eq!(encode(&decoded), bytes);
    }

    #[test]
    fn utf16_be_round_trips() {
        let mut bytes = UTF16BE_BOM.to_vec();
        for unit in "hi\r\n".encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }
        let decoded = decode(&bytes).unwrap();
        assert_eq!(decoded.encoding, Encoding::Utf16Be);
        assert_eq!(decoded.endings.summary(), LineEndingSummary::Crlf);
        assert_eq!(encode(&decoded), bytes);
    }

    #[test]
    fn nul_byte_is_refused_with_a_clear_reason() {
        let err = decode(b"a\0b").unwrap_err();
        assert_eq!(err, DecodeError::NulByte);
        assert!(err.to_string().to_lowercase().contains("nul"));
    }

    /// `FF FE` selects UTF-16 LE; the odd byte count after it is invalid
    /// UTF-16, reported as such rather than retried as UTF-8.
    #[test]
    fn invalid_utf16_after_a_bom_is_refused() {
        let err = decode(&[0xFF, 0xFE, 0xFF, 0x00, 0x80]).unwrap_err();
        assert_eq!(err, DecodeError::InvalidUtf16);
    }

    #[test]
    fn invalid_utf8_no_bom_is_refused() {
        let err = decode(&[0x80, 0x81, 0x82]).unwrap_err();
        assert_eq!(err, DecodeError::InvalidUtf8);
        assert!(err.to_string().to_lowercase().contains("utf-8"));
    }

    #[test]
    fn convert_to_makes_a_mixed_table_uniform() {
        let mut endings = LineEndings::from_parts(
            LineEnding::Lf,
            vec![LineEnding::Crlf, LineEnding::Lf, LineEnding::Cr],
        );
        assert_eq!(endings.summary(), LineEndingSummary::Mixed);
        endings.convert_to(LineEnding::Lf);
        assert_eq!(endings.summary(), LineEndingSummary::Lf);
        assert!(endings.iter().all(|e| e == LineEnding::Lf));
        assert_eq!(endings.len(), 3);
    }

    #[test]
    fn default_ending_matches_platform() {
        let expected = if cfg!(windows) {
            LineEnding::Crlf
        } else {
            LineEnding::Lf
        };
        assert_eq!(LineEnding::default_for_platform(), expected);
    }

    #[test]
    fn decoded_default_is_the_most_common_ending() {
        let decoded = decode(b"a\nb\r\nc\r\nd").unwrap();
        assert_eq!(decoded.endings.default_ending(), LineEnding::Crlf);
        let tie = decode(b"a\rb\nc").unwrap();
        assert_eq!(tie.endings.default_ending(), LineEnding::Cr);
    }

    #[test]
    fn insert_splits_the_line_and_moves_its_terminator_down() {
        use LineEnding::*;
        let mut endings = LineEndings::from_parts(Lf, vec![Crlf, Cr]);
        let edit = Edit::insert(Pos::new(0, 1), "x\ny");
        endings.apply_edit(&edit, &[Lf]);
        assert_eq!(endings.observed(), vec![Lf, Crlf, Cr]);
    }

    #[test]
    fn delete_across_lines_keeps_the_last_lines_terminator() {
        use LineEnding::*;
        let mut endings = LineEndings::from_parts(Lf, vec![Crlf, Lf, Cr]);
        let edit = Edit::delete(Range::new(Pos::new(0, 1), Pos::new(2, 0)));
        endings.apply_edit(&edit, &[]);
        assert_eq!(endings.observed(), vec![Cr]);
    }

    #[test]
    fn runs_stay_canonical_through_splices() {
        use LineEnding::*;
        let mut a = LineEndings::from_parts(Lf, vec![Lf, Lf, Crlf, Lf]);
        a.splice(2, 1, &[Lf]);
        assert_eq!(a, LineEndings::from_parts(Lf, vec![Lf; 4]));
        assert_eq!(a.runs.len(), 1);
        a.splice(10, 5, &[Cr]);
        assert_eq!(a.observed(), vec![Lf, Lf, Lf, Lf, Cr]);
        assert_eq!(a.get(4), Some(Cr));
        assert_eq!(a.get(5), None);
    }

    #[test]
    fn normalise_inserted_rewrites_cr_and_crlf() {
        use LineEnding::*;
        let endings = LineEndings::from_parts(Lf, Vec::new());
        let (text, kinds) = endings.normalise_inserted("a\r\nb\rc\nd");
        assert_eq!(text.as_deref(), Some("a\nb\nc\nd"));
        assert_eq!(kinds, vec![Crlf, Cr, Lf]);
        let (text, kinds) = endings.normalise_inserted("x\ny");
        assert_eq!(text, None);
        assert_eq!(kinds, vec![Lf]);
    }
}
