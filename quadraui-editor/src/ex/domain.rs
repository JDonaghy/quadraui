//! The ex command line over a host-defined address domain instead of a
//! [`crate::Document`]'s lines — a spreadsheet's cells, say, where
//! `:A1:C10s/foo/bar/`, `:2,5d`, `:'<,'>sort` and `:g/pat/d` should all
//! work the way they do in a text buffer.
//!
//! The host implements [`AddressSpace`] (what `.`, `$`, `'<`/`'>`, a bare
//! number and a `+n`/`-n` offset mean, plus any address spelling of its
//! own such as `A1`) and [`ExDomain`] (reading and writing the text at an
//! address, deleting rows), then calls [`execute_domain_line`]. The range
//! grammar and resolver are the same code the line instance
//! ([`super::execute_line`]) runs; the line domain simply never
//! contributes an address spelling of its own.
//!
//! Over a domain, the built-ins that make sense for any row/cell model
//! run here: `:s` (over every address [`ExDomain::addresses`] lists for
//! the range), `:g`/`:v` (matching each row's [`AddressSpace::row_text`]),
//! `:d` (whole rows), `:noh`, `:set`, and a bare range (jump). The
//! text-buffer verbs `:m`, `:t`/`:co`, `:norm`, `:earlier`/`:later`,
//! `:map`/`:unmap`/`:Keymaps` and `:ma[rk]` have no domain-neutral
//! meaning (`:mark`'s own target, `crate::document::MarkSet`, belongs to
//! the line instance alone), so they surface to the host as
//! [`Effect::HostCommand`] — as does every verb the host owns itself
//! (`:sort`, `:fmt`, `:w`). Before any `HostCommand`, the resolved range
//! is handed to [`ExDomain::host_range`] so the host knows what `:sort`
//! applies to. [`ExState::builtins`] narrows the set exactly as it does
//! for the line instance.
//!
//! [`ExState::current_line`] and [`ExState::visual_range`] are not read
//! here: `.` comes from [`AddressSpace::current`] and `'<`/`'>` from
//! [`AddressSpace::mark`]. The rest of [`ExState`] (last pattern, last
//! substitution, options, enabled built-ins) persists exactly as it does
//! for the line instance.

use std::fmt::Debug;

use quadraui_text::{Effect, Pos};

use super::builtins;
use super::command::{self, Verb};
use super::range::{self, LineRef};
use super::substitute::SubstitutePlan;
use super::ExState;

/// How a host's addresses resolve. Rows are the domain's line analogue:
/// a bare number names a row, `+n`/`-n` moves by rows, and `/pat/`
/// searches row text.
pub trait AddressSpace {
    /// One resolved address — a line index, a `(row, col)` cell, ….
    type Addr: Clone + Debug;

    /// Parses an address spelled in the host's own syntax (`A1`) off the
    /// front of `input`, returning it and the unconsumed rest. Tried
    /// before the built-in syntax at every address position, so it must
    /// not claim text that starts a command name (`d`, `s`, `sort`).
    /// Defaults to recognising nothing.
    fn parse_address<'s>(&self, input: &'s str) -> Option<(Self::Addr, &'s str)> {
        let _ = input;
        None
    }

    /// `.` — the cursor's address.
    fn current(&self) -> Self::Addr;

    /// `$` — the domain's last address (the far corner, for a grid). `%`
    /// spans from row 0's [`Self::row_addr`] to this.
    fn last(&self) -> Self::Addr;

    /// The address a bare row number names (0-based here; a typed `5`
    /// arrives as row 4), and where a `/pat/` search hit lands. Need not
    /// be in bounds: [`Self::offset`] clamps it.
    fn row_addr(&self, row: usize) -> Self::Addr;

    /// `'c` — a named mark. `'<`/`'>` are the last visual selection's
    /// bounds. Defaults to "mark not set" for every mark.
    fn mark(&self, mark: char) -> Result<Self::Addr, String> {
        Err(format!("E20: Mark not set: '{mark}"))
    }

    /// `addr` moved by `rows` rows (`+n`/`-n`; `0` for none), clamped into
    /// the domain's bounds. Every resolved address passes through here.
    fn offset(&self, addr: Self::Addr, rows: i64) -> Self::Addr;

    /// The row `addr` sits on.
    fn row_of(&self, addr: &Self::Addr) -> usize;

    /// How many rows the domain has.
    fn row_count(&self) -> usize;

    /// The text `:g` and a `/pat/` address match row `row` against.
    fn row_text(&self, row: usize) -> Option<String>;

    /// The two ends of a range, put in order (a backwards `4,2` becomes
    /// `2,4`; a grid's `C10:A1` becomes `A1:C10`).
    fn normalize(&self, a: Self::Addr, b: Self::Addr) -> (Self::Addr, Self::Addr);
}

/// The editing half of a host domain: what [`execute_domain_line`]'s
/// built-ins read and write.
pub trait ExDomain: AddressSpace {
    /// Every address the inclusive range `start..=end` covers, in
    /// document order — the cells `:s` visits.
    fn addresses(&self, start: &Self::Addr, end: &Self::Addr) -> Vec<Self::Addr>;

    /// The text at `addr`, or `None` if there is nothing there.
    fn text(&self, addr: &Self::Addr) -> Option<String>;

    /// Replaces the text at `addr`.
    fn set_text(&mut self, addr: &Self::Addr, text: String) -> Result<(), String>;

    /// Deletes rows `first..=last` (`:d`, `:g/pat/d`).
    fn delete_rows(&mut self, first: usize, last: usize) -> Result<(), String>;

    /// Moves the cursor (the next [`AddressSpace::current`]) to `addr`.
    fn set_current(&mut self, addr: Self::Addr);

    /// Where an [`Effect::Jump`] to `addr` points.
    fn jump_pos(&self, addr: &Self::Addr) -> Pos;

    /// The resolved range of the [`Effect::HostCommand`] about to be
    /// returned: `Some((start, end))` when one was typed, `None` when not.
    fn host_range(&mut self, range: Option<(Self::Addr, Self::Addr)>) {
        let _ = range;
    }

    /// Opens an undo group around one command line's edits.
    fn begin_undo_group(&mut self) {}

    /// Closes the group [`Self::begin_undo_group`] opened.
    fn end_undo_group(&mut self) {}
}

/// One address base in a host-domain range: either the built-in syntax
/// ([`LineRef`]) or an address the host parsed itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DomainRef<A> {
    /// `.`, `$`, `n`, `'x`, `/pat/`, `?pat?`.
    Line(LineRef),
    /// An address spelled in the host's own syntax ([`AddressSpace::parse_address`]).
    Host(A),
}

/// One address plus its `+n`/`-n` row offset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DomainAddress<A> {
    pub base: DomainRef<A>,
    pub offset: i64,
}

/// A host-domain command line's range, before resolution — the
/// counterpart of [`super::LineRange`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DomainRange<A> {
    /// No range was given.
    #[default]
    Default,
    /// One address.
    Single(DomainAddress<A>),
    /// Two addresses separated by `,`, `:` (`A1:C10`) or `;` (`true`:
    /// resolve the second with `.` moved to the first). `:` only parses
    /// as a separator when a host address parser is present
    /// ([`parse_domain_range`]); the line instance's own range parser
    /// never passes one, so its grammar never accepts `:`.
    Pair(DomainAddress<A>, DomainAddress<A>, bool),
}

/// Parses a leading range off `input` using `space`'s own address
/// spelling as well as the built-in syntax, returning it and the
/// unconsumed rest (the command).
pub fn parse_domain_range<'s, S: AddressSpace + ?Sized>(
    input: &'s str,
    space: &S,
) -> (DomainRange<S::Addr>, &'s str) {
    let host: range::HostParser<'_, S::Addr> = &|text| space.parse_address(text);
    range::parse_range_with(input, Some(host))
}

/// Resolves `range` against `space` to an ordered `(start, end)` pair;
/// `default` is what [`DomainRange::Default`] resolves to. An empty
/// `/pat/` reuses `state`'s last pattern.
pub fn resolve_domain_range<S: AddressSpace + ?Sized>(
    range: &DomainRange<S::Addr>,
    default: (S::Addr, S::Addr),
    space: &S,
    state: &ExState,
) -> Result<(S::Addr, S::Addr), String> {
    range::resolve_range_in(range, default, space, state.last_pattern.as_deref())
}

/// [`super::execute_line`] over a host domain: parses and runs one command
/// line (leading `:` optional) against `domain`. Errors come back as a
/// single [`Effect::Message`]; the whole line's edits sit inside one
/// [`ExDomain::begin_undo_group`]/[`ExDomain::end_undo_group`] pair.
pub fn execute_domain_line<D: ExDomain>(
    line: &str,
    domain: &mut D,
    state: &mut ExState,
) -> Vec<Effect> {
    let line = line.strip_prefix(':').unwrap_or(line);
    domain.begin_undo_group();
    let result = execute_inner(line, domain, state);
    domain.end_undo_group();
    match result {
        Ok(effects) => effects,
        Err(message) => vec![Effect::Message(message)],
    }
}

fn execute_inner<D: ExDomain>(
    line: &str,
    domain: &mut D,
    state: &mut ExState,
) -> Result<Vec<Effect>, String> {
    let (range, rest) = parse_domain_range(line, domain);
    if rest.is_empty() {
        return goto(&range, domain, state);
    }
    // `:k{x}` packs its mark name against the command letter the same way
    // the line instance's own `try_mark_k` has to special-case (see
    // `split_k_mark`'s own doc) — without this, `split_command` below
    // would take the whole `"kx"` run as the name, so this surfaces as
    // `HostCommand("kx", [])` rather than the `HostCommand("k", ["x"])`
    // shape `:mark x` already gets.
    let mark_k_name;
    let (name, bang, args): (&str, bool, &str) = match command::split_k_mark(rest) {
        Some(c) => {
            mark_k_name = c.to_string();
            ("k", false, mark_k_name.as_str())
        }
        None => command::split_command(rest),
    };
    match command::enabled_verb(name, state.builtins) {
        Some(Verb::Substitute) => substitute(&range, args, domain, state),
        Some(Verb::Global { vglobal }) => global(&range, args, bang || vglobal, domain, state),
        Some(Verb::NoHlSearch) => Ok(builtins::noh()),
        Some(Verb::Set) => Ok(builtins::set_option(&mut state.ctx, args)),
        Some(Verb::Delete) => delete(&range, domain, state),
        Some(
            Verb::Move
            | Verb::Copy
            | Verb::Normal
            | Verb::Earlier
            | Verb::Later
            | Verb::Map
            | Verb::Unmap
            | Verb::Keymaps
            | Verb::Join
            | Verb::Sort
            | Verb::Yank
            | Verb::Put
            | Verb::Mark
            | Verb::Undo
            | Verb::Redo,
        )
        | None => {
            let resolved = match range {
                DomainRange::Default => None,
                _ => Some(resolve_domain_range(
                    &range,
                    current_pair(domain),
                    domain,
                    state,
                )?),
            };
            domain.host_range(resolved);
            Ok(command::passthrough(name, bang, args))
        }
    }
}

fn current_pair<S: AddressSpace + ?Sized>(space: &S) -> (S::Addr, S::Addr) {
    let current = space.current();
    (current.clone(), current)
}

/// A bare range moves the cursor to its end — a no-op when
/// [`super::BuiltinSet::GOTO_LINE`] is off.
fn goto<D: ExDomain>(
    range: &DomainRange<D::Addr>,
    domain: &mut D,
    state: &ExState,
) -> Result<Vec<Effect>, String> {
    if matches!(range, DomainRange::Default)
        || !state.builtins.contains(super::BuiltinSet::GOTO_LINE)
    {
        return Ok(Vec::new());
    }
    let (_, end) = resolve_domain_range(range, current_pair(domain), domain, state)?;
    let pos = domain.jump_pos(&end);
    domain.set_current(end);
    Ok(vec![Effect::Jump { file: None, pos }])
}

/// `:s` over every address in the range, the cursor landing on the last
/// one substituted. A `[count]` restarts the range at its end and runs
/// `count` rows from there.
fn substitute<D: ExDomain>(
    range: &DomainRange<D::Addr>,
    args: &str,
    domain: &mut D,
    state: &mut ExState,
) -> Result<Vec<Effect>, String> {
    let plan = SubstitutePlan::parse(args, state)?;
    let (start, end) = resolve_domain_range(range, current_pair(domain), domain, state)?;
    let (start, end) = match plan.count {
        Some(count) if count > 0 => {
            let stop = domain.offset(end.clone(), count as i64 - 1);
            domain.normalize(end, stop)
        }
        _ => (start, end),
    };
    let addresses = domain.addresses(&start, &end);

    if plan.count_only {
        let texts = addresses.iter().filter_map(|addr| domain.text(addr));
        return Ok(plan.count_report(texts));
    }

    let mut last_matched = None;
    for addr in addresses {
        let Some(text) = domain.text(&addr) else {
            continue;
        };
        let Some(new_text) = plan.apply(&text) else {
            continue;
        };
        domain.set_text(&addr, new_text)?;
        last_matched = Some(addr);
    }
    match last_matched {
        Some(addr) => {
            domain.set_current(addr);
            Ok(Vec::new())
        }
        None => Ok(plan.not_found()),
    }
}

/// `:g`/`:v` over rows: runs the sub-command once per row whose
/// [`AddressSpace::row_text`] matches (or, `invert`, doesn't), with the
/// cursor on that row. Defaults to every row. Every row a sub-command
/// deletes is recorded (through [`RecordingDomain`]), so a later matched
/// row that a deletion already swallowed is skipped — never run on
/// whatever row took its place — and every surviving later row shifts by
/// the number of rows actually deleted before it, not just the running
/// total.
fn global<D: ExDomain>(
    range: &DomainRange<D::Addr>,
    args: &str,
    invert: bool,
    domain: &mut D,
    state: &mut ExState,
) -> Result<Vec<Effect>, String> {
    let (compiled, subcmd) = builtins::parse_global(args, state)?;
    let whole = (domain.offset(domain.row_addr(0), 0), domain.last());
    let (start, end) = resolve_domain_range(range, whole, domain, state)?;
    let matched: Vec<usize> = (domain.row_of(&start)..=domain.row_of(&end))
        .filter(|&row| {
            domain
                .row_text(row)
                .is_some_and(|text| compiled.is_match(&text) != invert)
        })
        .collect();

    let mut recording: RecordingDomain<'_, D::Addr> = RecordingDomain {
        inner: domain,
        deleted_spans: Vec::new(),
    };
    let mut effects = Vec::new();
    // The net shift applied so far (always <= 0: only deletions change
    // the row count within this loop). `deleted` holds every row span a
    // sub-command deleted, translated back into the original matched-row
    // numbering, so a later matched row can be checked against it.
    let mut shift = 0i64;
    let mut deleted: Vec<(usize, usize)> = Vec::new();
    for row in matched {
        if deleted.iter().any(|&(lo, hi)| row >= lo && row <= hi) {
            continue;
        }
        let current_row = row as i64 + shift;
        if current_row < 0 || current_row as usize >= recording.row_count() {
            continue;
        }
        let current_row = current_row as usize;
        if subcmd.is_empty() {
            if let Some(text) = recording.row_text(current_row) {
                effects.push(Effect::Message(text));
            }
            continue;
        }
        let before = recording.row_count() as i64;
        recording.set_current(recording.offset(recording.row_addr(current_row), 0));
        let spans_before = recording.deleted_spans.len();
        effects.extend(execute_inner(&subcmd, &mut recording, state)?);
        for &(first, last) in &recording.deleted_spans[spans_before..] {
            // `first`/`last` are in the row numbering just before this
            // sub-command ran (original numbering plus `shift`); undo
            // that shift to land back in the original matched-row space.
            let orig_first = (first as i64 - shift).max(0) as usize;
            let orig_last = (last as i64 - shift).max(0) as usize;
            deleted.push((orig_first, orig_last));
        }
        shift += recording.row_count() as i64 - before;
    }
    Ok(effects)
}

/// Wraps a domain, recording the row span of every [`ExDomain::delete_rows`]
/// call so [`global`] can tell which rows a sub-command actually removed.
/// Forwards everything else unchanged.
///
/// Holds the inner domain as a type-erased `dyn ExDomain<Addr = A>` rather
/// than a generic `D`: [`global`]'s sub-command dispatch goes back through
/// [`execute_inner`], which can itself call `global` again (a nested
/// `:g`) over this very wrapper. A generic `RecordingDomain<D>` would then
/// have to wrap itself (`RecordingDomain<RecordingDomain<D>>`,
/// `RecordingDomain<RecordingDomain<RecordingDomain<D>>>`, …), an infinite
/// family of monomorphized types. Fixing the wrapped type at the address
/// type `A` (shared by every domain in one call tree) keeps the recursion
/// to one concrete type no matter how deeply `:g` nests.
struct RecordingDomain<'a, A> {
    inner: &'a mut dyn ExDomain<Addr = A>,
    deleted_spans: Vec<(usize, usize)>,
}

impl<A: Clone + Debug> AddressSpace for RecordingDomain<'_, A> {
    type Addr = A;

    fn parse_address<'s>(&self, input: &'s str) -> Option<(Self::Addr, &'s str)> {
        self.inner.parse_address(input)
    }

    fn current(&self) -> Self::Addr {
        self.inner.current()
    }

    fn last(&self) -> Self::Addr {
        self.inner.last()
    }

    fn row_addr(&self, row: usize) -> Self::Addr {
        self.inner.row_addr(row)
    }

    fn mark(&self, mark: char) -> Result<Self::Addr, String> {
        self.inner.mark(mark)
    }

    fn offset(&self, addr: Self::Addr, rows: i64) -> Self::Addr {
        self.inner.offset(addr, rows)
    }

    fn row_of(&self, addr: &Self::Addr) -> usize {
        self.inner.row_of(addr)
    }

    fn row_count(&self) -> usize {
        self.inner.row_count()
    }

    fn row_text(&self, row: usize) -> Option<String> {
        self.inner.row_text(row)
    }

    fn normalize(&self, a: Self::Addr, b: Self::Addr) -> (Self::Addr, Self::Addr) {
        self.inner.normalize(a, b)
    }
}

impl<A: Clone + Debug> ExDomain for RecordingDomain<'_, A> {
    fn addresses(&self, start: &Self::Addr, end: &Self::Addr) -> Vec<Self::Addr> {
        self.inner.addresses(start, end)
    }

    fn text(&self, addr: &Self::Addr) -> Option<String> {
        self.inner.text(addr)
    }

    fn set_text(&mut self, addr: &Self::Addr, text: String) -> Result<(), String> {
        self.inner.set_text(addr, text)
    }

    fn delete_rows(&mut self, first: usize, last: usize) -> Result<(), String> {
        self.deleted_spans.push((first, last));
        self.inner.delete_rows(first, last)
    }

    fn set_current(&mut self, addr: Self::Addr) {
        self.inner.set_current(addr)
    }

    fn jump_pos(&self, addr: &Self::Addr) -> Pos {
        self.inner.jump_pos(addr)
    }

    fn host_range(&mut self, range: Option<(Self::Addr, Self::Addr)>) {
        self.inner.host_range(range)
    }

    fn begin_undo_group(&mut self) {
        self.inner.begin_undo_group()
    }

    fn end_undo_group(&mut self) {
        self.inner.end_undo_group()
    }
}

/// `:d` — deletes every row the range touches, leaving the cursor on the
/// row that took the first deleted row's place.
fn delete<D: ExDomain>(
    range: &DomainRange<D::Addr>,
    domain: &mut D,
    state: &ExState,
) -> Result<Vec<Effect>, String> {
    let (start, end) = resolve_domain_range(range, current_pair(domain), domain, state)?;
    let first = domain.row_of(&start);
    domain.delete_rows(first, domain.row_of(&end))?;
    domain.set_current(domain.offset(domain.row_addr(first), 0));
    Ok(Vec::new())
}
