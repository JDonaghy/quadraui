//! Ex command-line range syntax: `%`, `.`, `$`, `'<`/`'>`, `/pat/`, `?pat?`,
//! `n`, `n,m`, and `+`/`-` offsets on any address (`.+3`, `$-1`).
//!
//! This module only parses and resolves ranges to 0-based, inclusive line
//! indices into a [`crate::Document`] — it never mutates anything.

use quadraui_vim::vim_regex;

use crate::document::Document;

use super::ExState;

/// One address within a range — the part of the grammar before any
/// `+n`/`-n` offset is applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineRef {
    /// `.` — the cursor's current line.
    Current,
    /// `$` — the buffer's last line.
    Last,
    /// A literal 1-based line number, as typed (`0` names the line
    /// *before* the first — only meaningful as a `:m`/`:t` destination).
    Number(usize),
    /// `'<` / `'>` (or any other `'x`) — a named mark. Only `<`/`>` (the
    /// last Visual selection's bounds, from [`ExState::visual_range`]) are
    /// currently resolvable; any other letter reports "mark not set".
    Mark(char),
    /// `/pat/` — the next line at-or-after the current one (wrapping)
    /// whose text matches `pat`. An empty pattern reuses
    /// [`ExState::last_pattern`].
    SearchForward(String),
    /// `?pat?` — like [`Self::SearchForward`], searching backward instead.
    SearchBackward(String),
}

/// One address plus the `+n`/`-n` line offset following it (`0` when none
/// was given).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub base: LineRef,
    pub offset: i64,
}

/// An ex command line's range, before resolving against a particular
/// [`Document`]/[`ExState`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum LineRange {
    /// No range was given — the command's own default applies (most
    /// built-ins default to the current line; `:g`/`:v` default to the
    /// whole file).
    #[default]
    Default,
    /// A single address, naming one line.
    Single(Address),
    /// Two addresses separated by `,` or `;`. The `bool` is `true` for
    /// `;` — vim's own spelling for "resolve the first address, move the
    /// cursor there, *then* resolve the second relative to it" (`2;+1`
    /// means "line 2, then one past wherever that landed", not "one past
    /// wherever the cursor already was"), as opposed to `,`'s "resolve
    /// both ends against the same starting cursor line".
    Pair(Address, Address, bool),
}

/// Parses a leading range off `input`, returning it (or
/// [`LineRange::Default`] if `input` starts with no range syntax at all)
/// and whatever text follows it unconsumed.
pub fn parse_range(input: &str) -> (LineRange, &str) {
    if let Some(rest) = input.strip_prefix('%') {
        let whole = LineRange::Pair(
            Address {
                base: LineRef::Number(1),
                offset: 0,
            },
            Address {
                base: LineRef::Last,
                offset: 0,
            },
            false,
        );
        return (whole, rest);
    }
    let (first, rest) = parse_address(input);
    let Some(first) = first else {
        return (LineRange::Default, input);
    };
    let semicolon = rest.starts_with(';');
    if let Some(after_sep) = rest.strip_prefix(',').or_else(|| rest.strip_prefix(';')) {
        let (second, rest2) = parse_address(after_sep);
        let second = second.unwrap_or(Address {
            base: LineRef::Current,
            offset: 0,
        });
        (LineRange::Pair(first, second, semicolon), rest2)
    } else {
        (LineRange::Single(first), rest)
    }
}

/// Parses one address (base + offset) off the front of `input`. Returns
/// `None` (with `input` unconsumed) when there's no address syntax at all
/// — the caller then knows the range is over and `input` is the command
/// name.
pub(crate) fn parse_address(input: &str) -> (Option<Address>, &str) {
    let (base, rest) = parse_base(input);
    let (offset, rest) = parse_offset(rest);
    if base.is_none() && offset == 0 && rest.len() == input.len() {
        return (None, input);
    }
    let base = base.unwrap_or(LineRef::Current);
    (Some(Address { base, offset }), rest)
}

fn parse_base(input: &str) -> (Option<LineRef>, &str) {
    let mut chars = input.chars();
    match chars.next() {
        Some('.') => (Some(LineRef::Current), chars.as_str()),
        Some('$') => (Some(LineRef::Last), chars.as_str()),
        Some('\'') => match chars.next() {
            Some(c) => (Some(LineRef::Mark(c)), chars.as_str()),
            None => (None, input),
        },
        Some('/') => {
            let (pat, rest) = scan_delimited(chars.as_str(), '/');
            (Some(LineRef::SearchForward(pat)), rest)
        }
        Some('?') => {
            let (pat, rest) = scan_delimited(chars.as_str(), '?');
            (Some(LineRef::SearchBackward(pat)), rest)
        }
        Some(c) if c.is_ascii_digit() => {
            let end = input
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(input.len());
            let n: usize = input[..end].parse().unwrap_or(0);
            (Some(LineRef::Number(n)), &input[end..])
        }
        _ => (None, input),
    }
}

/// Scans `input` for the pattern up to the next unescaped `delim`,
/// consuming (but not keeping) that closing delimiter. A pattern with no
/// closing delimiter runs to the end of `input`.
fn scan_delimited(input: &str, delim: char) -> (String, &str) {
    let mut pat = String::new();
    let mut chars = input.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c == '\\' {
            if let Some(&(_, next)) = chars.peek() {
                pat.push(c);
                pat.push(next);
                chars.next();
                continue;
            }
            pat.push(c);
            continue;
        }
        if c == delim {
            return (pat, &input[i + 1..]);
        }
        pat.push(c);
    }
    (pat, "")
}

/// Parses zero or more `+n`/`-n` (or bare `+`/`-`, meaning `1`) terms,
/// summing them.
fn parse_offset(mut input: &str) -> (i64, &str) {
    let mut total = 0i64;
    loop {
        let sign = match input.chars().next() {
            Some('+') => 1,
            Some('-') => -1,
            _ => break,
        };
        let rest = &input[1..];
        let end = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        let magnitude: i64 = if end == 0 {
            1
        } else {
            rest[..end].parse().unwrap_or(1)
        };
        total += sign * magnitude;
        input = &rest[end..];
    }
    (total, input)
}

/// Resolves `addr` to a 0-based line index, clamped into the document's
/// current bounds.
pub fn resolve_address(addr: &Address, state: &ExState, doc: &Document) -> Result<usize, String> {
    let base = match &addr.base {
        LineRef::Current => state.current_line,
        LineRef::Last => doc.line_count().saturating_sub(1),
        LineRef::Number(n) => n.saturating_sub(1),
        LineRef::Mark('<') => state
            .visual_range
            .map(|(start, _)| start)
            .ok_or_else(|| "E20: Mark not set".to_string())?,
        LineRef::Mark('>') => state
            .visual_range
            .map(|(_, end)| end)
            .ok_or_else(|| "E20: Mark not set".to_string())?,
        LineRef::Mark(c) => return Err(format!("E20: Mark not set: '{c}")),
        LineRef::SearchForward(pat) => search_line(doc, state, pat, true)?,
        LineRef::SearchBackward(pat) => search_line(doc, state, pat, false)?,
    };
    let last = doc.line_count().saturating_sub(1) as i64;
    let resolved = (base as i64 + addr.offset).clamp(0, last);
    Ok(resolved as usize)
}

/// Resolves `range` to an inclusive `(start, end)` 0-based pair, swapping
/// a backwards pair into order. `default` is what [`LineRange::Default`]
/// resolves to — the current line for most built-ins, the whole file for
/// `:g`/`:v`.
pub fn resolve_range(
    range: &LineRange,
    default: (usize, usize),
    state: &ExState,
    doc: &Document,
) -> Result<(usize, usize), String> {
    let (start, end) = match range {
        LineRange::Default => return Ok(default),
        LineRange::Single(a) => {
            let line = resolve_address(a, state, doc)?;
            (line, line)
        }
        LineRange::Pair(a, b, semicolon) => {
            let first = resolve_address(a, state, doc)?;
            let second = if *semicolon {
                let moved = ExState {
                    current_line: first,
                    ..state.clone()
                };
                resolve_address(b, &moved, doc)?
            } else {
                resolve_address(b, state, doc)?
            };
            (first, second)
        }
    };
    Ok(if start <= end {
        (start, end)
    } else {
        (end, start)
    })
}

/// The next line (wrapping) matching `pat`, searching forward or backward
/// from [`ExState::current_line`]. An empty `pat` reuses
/// [`ExState::last_pattern`].
fn search_line(doc: &Document, state: &ExState, pat: &str, forward: bool) -> Result<usize, String> {
    let pattern = if pat.is_empty() {
        state
            .last_pattern
            .clone()
            .ok_or_else(|| "E35: No previous regular expression".to_string())?
    } else {
        pat.to_string()
    };
    let compiled = vim_regex::compile_with_keyword_class(
        &pattern,
        false,
        false,
        false,
        "",
        None,
        ("0-9A-Za-z_", "A-Za-z_"),
        true,
    )?;
    let n = doc.line_count();
    let order: Vec<usize> = if forward {
        (0..n).map(|i| (state.current_line + 1 + i) % n).collect()
    } else {
        (0..n)
            .map(|i| (state.current_line + n - 1 - i) % n)
            .collect()
    };
    for line in order {
        if let Some(text) = doc.line(line) {
            if compiled.is_match(&text) {
                return Ok(line);
            }
        }
    }
    Err(format!("E486: Pattern not found: {pattern}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::UndoKind;

    fn state_at(line: usize) -> ExState {
        ExState {
            current_line: line,
            ..ExState::default()
        }
    }

    #[test]
    fn percent_expands_to_the_whole_file() {
        let (range, rest) = parse_range("%s/a/b/");
        assert_eq!(rest, "s/a/b/");
        assert_eq!(
            range,
            LineRange::Pair(
                Address {
                    base: LineRef::Number(1),
                    offset: 0
                },
                Address {
                    base: LineRef::Last,
                    offset: 0
                },
                false
            )
        );
    }

    #[test]
    fn dot_dollar_and_number_parse_as_addresses() {
        let (range, rest) = parse_range(".,$d");
        assert_eq!(rest, "d");
        assert_eq!(
            range,
            LineRange::Pair(
                Address {
                    base: LineRef::Current,
                    offset: 0
                },
                Address {
                    base: LineRef::Last,
                    offset: 0
                },
                false
            )
        );

        let (range, rest) = parse_range("3,7d");
        assert_eq!(rest, "d");
        assert_eq!(
            range,
            LineRange::Pair(
                Address {
                    base: LineRef::Number(3),
                    offset: 0
                },
                Address {
                    base: LineRef::Number(7),
                    offset: 0
                },
                false
            )
        );
    }

    #[test]
    fn offsets_apply_on_top_of_a_base_address() {
        let (range, rest) = parse_range(".+3d");
        assert_eq!(rest, "d");
        assert_eq!(
            range,
            LineRange::Single(Address {
                base: LineRef::Current,
                offset: 3
            })
        );

        let (range, rest) = parse_range("$-1,$d");
        assert_eq!(rest, "d");
        assert_eq!(
            range,
            LineRange::Pair(
                Address {
                    base: LineRef::Last,
                    offset: -1
                },
                Address {
                    base: LineRef::Last,
                    offset: 0
                },
                false
            )
        );
    }

    #[test]
    fn no_range_syntax_leaves_input_untouched() {
        let (range, rest) = parse_range("write foo.txt");
        assert_eq!(range, LineRange::Default);
        assert_eq!(rest, "write foo.txt");
    }

    #[test]
    fn visual_marks_resolve_from_ex_state() {
        let doc = Document::from_text("a\nb\nc\nd", UndoKind::Linear);
        let mut state = state_at(0);
        state.visual_range = Some((1, 2));
        let (range, _) = parse_range("'<,'>d");
        let (start, end) = resolve_range(&range, (0, 0), &state, &doc).unwrap();
        assert_eq!((start, end), (1, 2));
    }

    #[test]
    fn search_address_finds_the_next_matching_line_wrapping() {
        let doc = Document::from_text("foo\nbar\nbaz\nqux", UndoKind::Linear);
        let state = state_at(2);
        let (range, _) = parse_range("/ba/");
        let (start, _) = resolve_range(&range, (0, 0), &state, &doc).unwrap();
        // Searching forward from line 2 ("baz") wraps to line 1 ("bar")
        // before line 2 itself, since vim's search starts *after* the
        // current line.
        assert_eq!(start, 1);
    }

    #[test]
    fn a_backwards_pair_is_swapped_into_order() {
        let doc = Document::from_text("a\nb\nc\nd", UndoKind::Linear);
        let state = state_at(0);
        let (range, _) = parse_range("4,2d");
        let (start, end) = resolve_range(&range, (0, 0), &state, &doc).unwrap();
        assert_eq!((start, end), (1, 3));
    }

    #[test]
    fn a_semicolon_resolves_the_second_address_from_the_first() {
        let doc = Document::from_text("a\nb\nc\nd", UndoKind::Linear);
        let state = state_at(0);
        // The cursor starts on line 0, but `;` moves it to line 1 (`2`)
        // before resolving `+1` — so the second address is line 2, not
        // line 1 (which is what a `,` here would have given).
        let (range, _) = parse_range("2;+1d");
        let (start, end) = resolve_range(&range, (0, 0), &state, &doc).unwrap();
        assert_eq!((start, end), (1, 2));
    }

    #[test]
    fn a_comma_resolves_both_addresses_from_the_original_cursor() {
        let doc = Document::from_text("a\nb\nc\nd", UndoKind::Linear);
        let state = state_at(0);
        // Same addresses as the `;` test above, but `,` resolves `+1`
        // against the cursor's *original* line (0), not where `2`
        // resolved to — giving line 1 on both ends instead of 1 and 2.
        let (range, _) = parse_range("2,+1d");
        let (start, end) = resolve_range(&range, (0, 0), &state, &doc).unwrap();
        assert_eq!((start, end), (1, 1));
    }
}
