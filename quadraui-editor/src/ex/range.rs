//! Ex command-line range syntax: `%`, `.`, `$`, `'<`/`'>`, `/pat/`, `?pat?`,
//! `n`, `n,m`, and `+`/`-` offsets on any address (`.+3`, `$-1`).
//!
//! This module only parses and resolves ranges — it never mutates
//! anything. The grammar and the resolver are generic over an
//! [`AddressSpace`]: [`parse_range`]/[`resolve_range`] are the line
//! instance over a [`crate::Document`], and [`super::domain`] runs the same
//! code over a host-supplied address type (spreadsheet cells, say), where
//! the host may also contribute its own address spelling (`A1`).

use std::convert::Infallible;

use quadraui_vim::vim_regex;

use crate::document::Document;

use super::domain::{AddressSpace, DomainAddress, DomainRange, DomainRef};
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
    let (range, rest) = parse_range_with::<Infallible>(input, None);
    (line_range_from(range), rest)
}

/// A host's own address parser: given the remaining command line, the
/// address it spells at the front (if any) and the text after it.
pub(crate) type HostParser<'p, A> = &'p dyn for<'s> Fn(&'s str) -> Option<(A, &'s str)>;

/// The range grammar, generic over a host address type. `host`, when
/// given, is tried at every address position before the built-in syntax
/// (`.`, `$`, `n`, `'x`, `/pat/`, `?pat?`), and also enables `:` as a
/// pair separator (`A1:C10`) alongside `,`/`;` — the line instance passes
/// `None`, so its grammar is exactly vim's.
pub(crate) fn parse_range_with<'s, A>(
    input: &'s str,
    host: Option<HostParser<'_, A>>,
) -> (DomainRange<A>, &'s str) {
    if let Some(rest) = input.strip_prefix('%') {
        let whole = DomainRange::Pair(
            DomainAddress {
                base: DomainRef::Line(LineRef::Number(1)),
                offset: 0,
            },
            DomainAddress {
                base: DomainRef::Line(LineRef::Last),
                offset: 0,
            },
            false,
        );
        return (whole, rest);
    }
    let (first, rest) = parse_address_with(input, host);
    let (first, rest) = match first {
        Some(first) => (first, rest),
        // No address at all before a `,`/`;` (`:,/pat/d`, `:;+1d`) means
        // the first address is `.` — vim's own default for a pair's
        // omitted left side, same as the right side already defaults to
        // `.` a few lines down. Anything else with no address at all
        // (`write foo.txt`) is genuinely not a range.
        None if input.starts_with(',') || input.starts_with(';') => (
            DomainAddress {
                base: DomainRef::Line(LineRef::Current),
                offset: 0,
            },
            input,
        ),
        None => return (DomainRange::Default, input),
    };
    if host.is_some() {
        if let Some(after_colon) = rest.strip_prefix(':') {
            if let (Some(second), rest2) = parse_address_with(after_colon, host) {
                return (DomainRange::Pair(first, second, false), rest2);
            }
        }
    }
    let semicolon = rest.starts_with(';');
    if let Some(after_sep) = rest.strip_prefix(',').or_else(|| rest.strip_prefix(';')) {
        let (second, rest2) = parse_address_with(after_sep, host);
        let second = second.unwrap_or(DomainAddress {
            base: DomainRef::Line(LineRef::Current),
            offset: 0,
        });
        (DomainRange::Pair(first, second, semicolon), rest2)
    } else {
        (DomainRange::Single(first), rest)
    }
}

/// Parses one address (base + offset) off the front of `input`. Returns
/// `None` (with `input` unconsumed) when there's no address syntax at all
/// — the caller then knows the range is over and `input` is the command
/// name.
pub(crate) fn parse_address(input: &str) -> (Option<Address>, &str) {
    let (addr, rest) = parse_address_with::<Infallible>(input, None);
    (addr.map(line_address_from), rest)
}

fn parse_address_with<'s, A>(
    input: &'s str,
    host: Option<HostParser<'_, A>>,
) -> (Option<DomainAddress<A>>, &'s str) {
    if let Some((addr, rest)) = host.and_then(|parse| parse(input)) {
        let (offset, rest) = parse_offset(rest);
        return (
            Some(DomainAddress {
                base: DomainRef::Host(addr),
                offset,
            }),
            rest,
        );
    }
    let (base, rest) = parse_base(input);
    let (offset, rest) = parse_offset(rest);
    if base.is_none() && offset == 0 && rest.len() == input.len() {
        return (None, input);
    }
    let base = base.unwrap_or(LineRef::Current);
    (
        Some(DomainAddress {
            base: DomainRef::Line(base),
            offset,
        }),
        rest,
    )
}

fn line_address_from(addr: DomainAddress<Infallible>) -> Address {
    let base = match addr.base {
        DomainRef::Line(base) => base,
        DomainRef::Host(never) => match never {},
    };
    Address {
        base,
        offset: addr.offset,
    }
}

fn line_range_from(range: DomainRange<Infallible>) -> LineRange {
    match range {
        DomainRange::Default => LineRange::Default,
        DomainRange::Single(a) => LineRange::Single(line_address_from(a)),
        DomainRange::Pair(a, b, semicolon) => {
            LineRange::Pair(line_address_from(a), line_address_from(b), semicolon)
        }
    }
}

/// A line address lifted into the generic shape the shared resolver
/// takes.
fn domain_address_from<A>(addr: &Address) -> DomainAddress<A> {
    DomainAddress {
        base: DomainRef::Line(addr.base.clone()),
        offset: addr.offset,
    }
}

fn domain_range_from<A>(range: &LineRange) -> DomainRange<A> {
    match range {
        LineRange::Default => DomainRange::Default,
        LineRange::Single(a) => DomainRange::Single(domain_address_from(a)),
        LineRange::Pair(a, b, semicolon) => {
            DomainRange::Pair(domain_address_from(a), domain_address_from(b), *semicolon)
        }
    }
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

/// A [`Document`] seen as an [`AddressSpace`] of 0-based line indices,
/// with `.` and `'<`/`'>` read from an [`ExState`].
struct LineSpace<'a> {
    doc: &'a Document,
    state: &'a ExState,
}

impl AddressSpace for LineSpace<'_> {
    type Addr = usize;

    fn current(&self) -> usize {
        self.state.current_line
    }

    fn last(&self) -> usize {
        self.doc.line_count().saturating_sub(1)
    }

    fn row_addr(&self, row: usize) -> usize {
        row
    }

    fn mark(&self, mark: char) -> Result<usize, String> {
        match mark {
            '<' => self
                .state
                .visual_range
                .map(|(start, _)| start)
                .ok_or_else(|| "E20: Mark not set".to_string()),
            '>' => self
                .state
                .visual_range
                .map(|(_, end)| end)
                .ok_or_else(|| "E20: Mark not set".to_string()),
            c => self
                .state
                .marks
                .get(&c)
                .copied()
                .ok_or_else(|| format!("E20: Mark not set: '{c}")),
        }
    }

    fn offset(&self, addr: usize, rows: i64) -> usize {
        let last = self.last() as i64;
        (addr as i64 + rows).clamp(0, last) as usize
    }

    fn row_of(&self, addr: &usize) -> usize {
        *addr
    }

    fn row_count(&self) -> usize {
        self.doc.line_count()
    }

    fn row_text(&self, row: usize) -> Option<String> {
        self.doc.line(row).map(|text| text.into_owned())
    }

    fn normalize(&self, a: usize, b: usize) -> (usize, usize) {
        if a <= b {
            (a, b)
        } else {
            (b, a)
        }
    }
}

/// Resolves `addr` to a 0-based line index, clamped into the document's
/// current bounds.
pub fn resolve_address(addr: &Address, state: &ExState, doc: &Document) -> Result<usize, String> {
    let space = LineSpace { doc, state };
    resolve_address_in(
        &domain_address_from(addr),
        &state.current_line,
        &space,
        state.last_pattern.as_deref(),
    )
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
    let space = LineSpace { doc, state };
    resolve_range_in(
        &domain_range_from(range),
        default,
        &space,
        state.last_pattern.as_deref(),
    )
}

/// Resolves one address against `space`, with `.` meaning `current`.
/// `last_pattern` is what an empty `//`/`??` search reuses.
pub(crate) fn resolve_address_in<S: AddressSpace + ?Sized>(
    addr: &DomainAddress<S::Addr>,
    current: &S::Addr,
    space: &S,
    last_pattern: Option<&str>,
) -> Result<S::Addr, String> {
    let base = match &addr.base {
        DomainRef::Host(a) => a.clone(),
        DomainRef::Line(LineRef::Current) => current.clone(),
        DomainRef::Line(LineRef::Last) => space.last(),
        DomainRef::Line(LineRef::Number(n)) => space.row_addr(n.saturating_sub(1)),
        DomainRef::Line(LineRef::Mark(c)) => space.mark(*c)?,
        DomainRef::Line(LineRef::SearchForward(pat)) => {
            let from = space.row_of(current);
            space.row_addr(search_row(space, from, last_pattern, pat, true)?)
        }
        DomainRef::Line(LineRef::SearchBackward(pat)) => {
            let from = space.row_of(current);
            space.row_addr(search_row(space, from, last_pattern, pat, false)?)
        }
    };
    Ok(space.offset(base, addr.offset))
}

/// Resolves `range` against `space` to an ordered `(start, end)` pair
/// (ordered by [`AddressSpace::normalize`]). `default` is what
/// [`DomainRange::Default`] resolves to. A `;` pair resolves its second
/// address with `.` moved to wherever the first landed; a `,` (or `:`)
/// pair resolves both against [`AddressSpace::current`].
pub(crate) fn resolve_range_in<S: AddressSpace + ?Sized>(
    range: &DomainRange<S::Addr>,
    default: (S::Addr, S::Addr),
    space: &S,
    last_pattern: Option<&str>,
) -> Result<(S::Addr, S::Addr), String> {
    let current = space.current();
    let (start, end) = match range {
        DomainRange::Default => return Ok(default),
        DomainRange::Single(a) => {
            let addr = resolve_address_in(a, &current, space, last_pattern)?;
            (addr.clone(), addr)
        }
        DomainRange::Pair(a, b, semicolon) => {
            let first = resolve_address_in(a, &current, space, last_pattern)?;
            let from = if *semicolon { &first } else { &current };
            let second = resolve_address_in(b, from, space, last_pattern)?;
            (first, second)
        }
    };
    Ok(space.normalize(start, end))
}

/// The next row (wrapping) whose text matches `pat`, searching forward or
/// backward from row `from`. An empty `pat` reuses `last_pattern`.
fn search_row<S: AddressSpace + ?Sized>(
    space: &S,
    from: usize,
    last_pattern: Option<&str>,
    pat: &str,
    forward: bool,
) -> Result<usize, String> {
    let pattern = if pat.is_empty() {
        last_pattern
            .map(str::to_string)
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
    let n = space.row_count();
    let order: Vec<usize> = if forward {
        (0..n).map(|i| (from + 1 + i) % n).collect()
    } else {
        (0..n).map(|i| (from + n - 1 - i) % n).collect()
    };
    for row in order {
        if let Some(text) = space.row_text(row) {
            if compiled.is_match(&text) {
                return Ok(row);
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

    #[test]
    fn a_pair_with_no_first_address_defaults_it_to_the_current_line() {
        let doc = Document::from_text("a\nb\nc\nd", UndoKind::Linear);
        let state = state_at(1);
        let (range, rest) = parse_range(",/c/d");
        assert_eq!(rest, "d");
        let (start, end) = resolve_range(&range, (0, 0), &state, &doc).unwrap();
        // Current line (1) through the next line matching "c" (2).
        assert_eq!((start, end), (1, 2));

        let (range, rest) = parse_range(";+1d");
        assert_eq!(rest, "d");
        let (start, end) = resolve_range(&range, (0, 0), &state, &doc).unwrap();
        assert_eq!((start, end), (1, 2));
    }
}
