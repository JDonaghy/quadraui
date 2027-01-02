//! [`Syntax`]: one buffer's tree-sitter parser, its most recent tree and
//! text, and the highlight query run over it.
//!
//! A buffer is reparsed incrementally in one of two ways:
//!
//! * [`Syntax::apply_edit`] takes the same [`Edit`] the buffer itself
//!   applied, converts it to a tree-sitter [`InputEdit`] exactly, and
//!   reparses against the edited previous tree.
//! * [`Syntax::reparse_incremental`] takes the buffer's whole new text and
//!   reconstructs the [`InputEdit`] by diffing it against the previous
//!   text, for hosts with many mutation paths (undo, paste, macros) that
//!   don't each report their edit.
//!
//! Both feed the same incremental parse, and both leave highlights
//! byte-for-byte equal to a from-scratch parse of the same text.
//! [`Syntax::line_highlights`] reads them out per line as
//! [`HighlightSpan`]s.

use quadraui_text::{Edit, EditError, Pos};
use streaming_iterator::StreamingIterator;
use tree_sitter::{
    InputEdit, Language, ParseOptions, ParseState, Parser, Point, Query, QueryCursor, Tree,
};

use std::cell::RefCell;
use std::ops::ControlFlow;
use std::time::Duration;

use crate::highlight::{split_into_lines, split_into_lines_range, HighlightSpan};
use crate::language::SyntaxLanguage;

/// A monotonic clock a [`Syntax`] parse budget measures elapsed time
/// against. Injectable through [`Syntax::set_parse_clock`] so a budget
/// test can drive cancellation deterministically — a fixed number of
/// ticks, never wall time, which would make "does this cancel by the Nth
/// progress check" flaky across machines of different speeds — and so a
/// `wasm32-unknown-unknown` build never calls an unavailable OS clock:
/// [`SystemParseClock`], the default, wraps `web_time::Instant` rather
/// than `std::time::Instant`, which panics on that target.
pub trait ParseClock {
    /// Marks the start of a new parse attempt's budget window.
    fn start(&mut self);
    /// Time elapsed since the most recent [`Self::start`] call (zero if
    /// [`Self::start`] was never called).
    fn elapsed(&mut self) -> Duration;
}

/// The default [`ParseClock`]: wall-clock time via `web_time::Instant`,
/// which is `std::time::Instant` on every native target and
/// `Performance.now()` on `wasm32-unknown-unknown`.
#[derive(Debug, Default)]
pub struct SystemParseClock {
    start: Option<web_time::Instant>,
}

impl ParseClock for SystemParseClock {
    fn start(&mut self) {
        self.start = Some(web_time::Instant::now());
    }

    fn elapsed(&mut self) -> Duration {
        self.start.map_or(Duration::ZERO, |start| start.elapsed())
    }
}

/// The default parse budget ([`Syntax::parse_budget`]): sized so one
/// incremental reparse comfortably fits inside a 60 Hz frame (~16.7 ms)
/// alongside everything else a keystroke also has to do that frame
/// (layout, paint). Pathological input (deep error recovery, a huge
/// generated file) is the only thing expected to ever hit this; ordinary
/// edits finish in a small fraction of it.
pub const DEFAULT_PARSE_BUDGET: Duration = Duration::from_millis(8);

/// [`Syntax::visible_line_highlights`]'s memo of its last call: unchanged
/// since then (same edit version, same requested line window), a repeat
/// call — the common case for an unedited, unscrolled frame — is a clone
/// of already-computed spans instead of another tree-sitter query.
#[derive(Debug, Clone)]
struct VisibleHighlightCache {
    version: u64,
    start_line: usize,
    end_line: usize,
    lines: Vec<Vec<HighlightSpan>>,
}

pub struct Syntax {
    parser: Parser,
    query: Query,
    language: SyntaxLanguage,
    /// Most recently produced parse tree, *or* — while [`Self::is_stale`]
    /// — the previous tree with every edit since the last completed parse
    /// applied via `tree.edit()` but not yet reparsed: still valid to
    /// index against [`Self::last_text`] (that is the postcondition
    /// `Tree::edit` exists to provide), just not necessarily structurally
    /// accurate in or near the edited region. The next (non-stale)
    /// reparse `tree.edit()`s it with the [`InputEdit`] for the change
    /// ([`Syntax::apply_edit`] derives that from an [`Edit`],
    /// [`Syntax::reparse_incremental`] by diffing texts — see
    /// [`compute_edit`]) and passes it back into `parser.parse()` as the
    /// reuse baseline.
    last_tree: Option<Tree>,
    /// Full text of the most recently produced `last_tree` — or, while
    /// [`Self::is_stale`], the current text with every pending edit
    /// already applied, kept up to date regardless of whether the parse
    /// behind it has finished. The base an [`Edit`] is applied to, or the
    /// next text is diffed against. `None` before the first parse attempt
    /// (including one that never finished — see [`Self::try_parse`]).
    last_text: Option<String>,
    /// Bumped on every reparse that actually changed `last_tree` or
    /// `last_text` (full, incremental, or newly stale — never on
    /// [`SyntaxReparseOutcome::Unchanged`]). The key [`VisibleHighlightCache`]
    /// is checked against, so a cached window survives exactly as long as
    /// the tree (or stale placeholder) it was extracted from.
    version: u64,
    visible_cache: RefCell<Option<VisibleHighlightCache>>,
    /// Running counters of how reparses were satisfied.
    stats: SyntaxStats,
    /// How long one parse attempt ([`Self::try_parse`]) may run before it
    /// is cancelled and this `Syntax` goes stale. `None` disables the
    /// budget entirely — every parse always runs to completion, exactly
    /// as before this existed.
    budget: Option<Duration>,
    /// The clock [`Self::budget`] is measured against. See [`ParseClock`].
    clock: Box<dyn ParseClock>,
    /// `Some` exactly when [`Self::is_stale`] — what [`Self::continue_parse`]
    /// needs to resume (or, if another edit lands first, to fold that
    /// edit's own effect into) the cancelled attempt.
    pending: Option<PendingParse>,
}

/// What a cancelled [`Syntax::try_parse`] attempt needs to finish later.
///
/// Carries no tree of its own — the tree (or the lack of one, for a first
/// parse that never completed) lives in [`Syntax::last_tree`] throughout,
/// already `tree.edit()`-ed for every edit applied so far, so
/// [`Syntax::continue_parse`] and a same-attempt resume share the exact
/// mechanism a fresh attempt uses.
#[derive(Debug, Clone, Copy)]
struct PendingParse {
    /// The `InputEdit` the eventual [`SyntaxReparseOutcome::Incremental`]
    /// reports, or `None` when this pending parse has no previous tree to
    /// diff against at all (the first parse of a new `Syntax`, or one
    /// that lost its tree) — i.e. it resolves to
    /// [`SyntaxReparseOutcome::Full`] once finished, which carries no edit.
    edit: Option<InputEdit>,
    /// The smallest `[start, end)` byte window — widened by every edit
    /// applied while still pending, same reasoning as the multi-edit case
    /// in [`Syntax::reparse_with_edits_from_chunks`]'s own seed — that
    /// [`Syntax::finish_incremental`] starts its rehighlight-bound search
    /// from once the parse actually finishes.
    ///
    /// Always kept in the byte frame of the *current* [`Syntax::last_text`]
    /// (the text with every edit applied so far, including the one that
    /// just landed), never a stale snapshot of an earlier frame: every
    /// caller that widens this shifts it through the new edit first via
    /// [`shift_seed_through_edit`] before unioning it with that edit's own
    /// range, which is already expressed in the same, current frame.
    seed_start: usize,
    seed_end: usize,
}

/// Widens `this` to also cover `prior`, if there is one — the seed
/// bookkeeping every entry point does when an edit lands on top of an
/// already-pending parse, so finishing it never forgets an earlier
/// pending edit's own rehighlight bound. See [`PendingParse::seed_start`].
///
/// Both `prior` and `this` must already be in the same byte frame (the
/// text this call's own edit produces) — callers get there by running
/// `prior` through [`shift_seed_through_edit`] first, since
/// [`PendingParse::seed_start`]/`seed_end` are recorded in the frame of
/// the text *before* the new edit, not after.
fn widen_seed(prior: Option<(usize, usize)>, this: (usize, usize)) -> (usize, usize) {
    match prior {
        Some((start, end)) => (start.min(this.0), end.max(this.1)),
        None => this,
    }
}

/// Maps a single byte offset from the frame `edit` was computed against
/// (the text *before* it) into the frame `edit` produces (the text
/// *after* it) — the same kind of offset adjustment `Tree::edit` itself
/// does internally for node positions, but exposed here for a plain
/// `usize` rehighlight-seed bound, which carries no tree node to ask.
///
/// A `b` at or before `edit.start_byte` is untouched by the edit and maps
/// to itself; one at or after `edit.old_end_byte` shifts by the edit's
/// byte delta. One strictly inside `[start_byte, old_end_byte)` — i.e.
/// text the edit itself replaced — has no exact image in the new frame,
/// so this picks the conservative (widening, never narrowing) side for
/// the role being mapped: `edit.start_byte` for a range's lower bound,
/// `edit.new_end_byte` for its upper bound. That keeps a widened seed a
/// superset of the true answer in every case, which is all
/// [`Syntax::finish_incremental`] needs from it.
fn shift_byte_through_edit(b: usize, edit: &InputEdit, round_up: bool) -> usize {
    if b <= edit.start_byte {
        b
    } else if b >= edit.old_end_byte {
        if edit.new_end_byte >= edit.old_end_byte {
            b + (edit.new_end_byte - edit.old_end_byte)
        } else {
            b - (edit.old_end_byte - edit.new_end_byte)
        }
    } else if round_up {
        edit.new_end_byte
    } else {
        edit.start_byte
    }
}

/// [`shift_byte_through_edit`] applied to both ends of a `[start, end)`
/// seed range — what every caller of [`widen_seed`] runs a
/// [`PendingParse`]'s own seed through before unioning it with a new
/// edit's range, so the two halves of that union are in the same byte
/// frame. See [`PendingParse::seed_start`] for why that matters: without
/// this, a seed recorded against an earlier pending edit's own frame gets
/// unioned against a later edit's frame as if the byte offsets meant the
/// same thing in both, which they don't once the later edit has shifted
/// anything at or after the earlier edit's own position.
fn shift_seed_through_edit(seed: (usize, usize), edit: &InputEdit) -> (usize, usize) {
    (
        shift_byte_through_edit(seed.0, edit, false),
        shift_byte_through_edit(seed.1, edit, true),
    )
}

/// Running counters of how [`Syntax`] reparses were satisfied. See
/// [`Syntax::stats`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyntaxStats {
    /// Parses that had no previous tree/text to diff against (or where the
    /// diff couldn't be reused), so ran a full `parser.parse(text, None)`.
    pub full_parses: usize,
    /// Parses that reused the previous tree via `tree.edit()` +
    /// `parser.parse(text, Some(&old_tree))`.
    pub incremental_parses: usize,
    /// Calls where the text was byte-for-byte identical to the last call —
    /// no parse ran at all.
    pub unchanged_parses: usize,
}

/// What [`Syntax::reparse_incremental`] had to do, and — for the
/// incremental case — which byte range of the *new* text needs its
/// highlights re-extracted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyntaxReparseOutcome {
    /// `text` was byte-for-byte identical to the last call. No parse ran;
    /// cached highlights are still valid as-is.
    Unchanged,
    /// No previous tree to diff against (first parse for this `Syntax`, or
    /// the previous tree was unexpectedly missing) — a full
    /// `parser.parse(text, None)` ran. Callers must re-extract highlights
    /// for the whole file.
    Full,
    /// `tree.edit()` + an incremental `parser.parse(text, Some(&old_tree))`
    /// ran. `rehighlight_start..rehighlight_end` (byte offsets into the
    /// *new* text) covers the edit itself plus everything tree-sitter's
    /// `Tree::changed_ranges` reports as structurally different —
    /// re-extracting highlights over just that span and splicing the
    /// result into a host's byte-shifted cached set is equivalent to, but
    /// far cheaper
    /// than, re-extracting over the whole file.
    Incremental {
        edit: InputEdit,
        rehighlight_start: usize,
        rehighlight_end: usize,
    },
    /// The parse ran out of its [`Syntax::parse_budget`] before finishing
    /// and was cancelled. [`Syntax::text`] already reflects this edit —
    /// it is never left behind — but [`Syntax::tree`] is still the
    /// previous tree, `tree.edit()`-ed for this change so its positions
    /// line up with the new text without having actually been reparsed.
    /// [`Syntax::is_stale`] now reports `true`; call
    /// [`Syntax::continue_parse`] to finish it. If another edit lands
    /// first, this edit's own effect is preserved — the next attempt
    /// (whether from [`Syntax::continue_parse`] or the usual reparse
    /// entry points) folds it in rather than losing it.
    ///
    /// `edit` is the same [`InputEdit`] [`SyntaxReparseOutcome::Incremental`]
    /// would have reported for this change — `tree.edit()` already applied
    /// it, it is just as valid to record for a later exact-replay undo/redo
    /// as it would have been had this parse not been cancelled. `None`
    /// exactly when there was no previous tree to diff against at all (a
    /// first parse that never completed), matching
    /// [`SyntaxReparseOutcome::Full`]'s own lack of one.
    Stale { edit: Option<InputEdit> },
}

impl Syntax {
    /// Create a new Syntax highlighter for a specific language
    pub fn new_for_language(language: SyntaxLanguage) -> Self {
        Self::new_for_language_with_query(language, None)
    }

    /// Create a Syntax highlighter, optionally using a custom highlight query.
    /// Falls back to the built-in query if `override_query` is None or fails to compile.
    pub fn new_for_language_with_query(
        language: SyntaxLanguage,
        override_query: Option<&str>,
    ) -> Self {
        let mut parser = Parser::new();
        let ts_language = language.ts_language();
        parser
            .set_language(&ts_language)
            .expect("Error loading grammar");

        let query = if let Some(oq) = override_query {
            Query::new(&ts_language, oq).unwrap_or_else(|_| {
                // Override failed to compile; fall back to built-in
                Query::new(&ts_language, language.query_source())
                    .expect("Error compiling built-in query")
            })
        } else {
            Query::new(&ts_language, language.query_source()).expect("Error compiling query")
        };

        Self {
            parser,
            query,
            language,
            last_tree: None,
            last_text: None,
            version: 0,
            visible_cache: RefCell::new(None),
            stats: SyntaxStats::default(),
            budget: Some(DEFAULT_PARSE_BUDGET),
            clock: Box::new(SystemParseClock::default()),
            pending: None,
        }
    }

    /// Create a new Syntax highlighter, detecting language from file path.
    /// Looks up override queries from the provided map keyed by language ID.
    pub fn new_from_path(path: Option<&str>) -> Option<Self> {
        Self::new_from_path_with_overrides(path, None)
    }

    /// Create a new Syntax highlighter with optional highlight query overrides.
    pub fn new_from_path_with_overrides(
        path: Option<&str>,
        overrides: Option<&std::collections::HashMap<String, String>>,
    ) -> Option<Self> {
        let lang = path.and_then(SyntaxLanguage::from_path)?;
        let override_query = overrides
            .and_then(|m| m.get(lang.language_id()))
            .map(|s| s.as_str());
        Some(Self::new_for_language_with_query(lang, override_query))
    }

    /// Create a Syntax from an LSP language identifier (e.g. "rust", "python").
    pub fn new_from_language_id(id: &str) -> Option<Self> {
        Self::new_from_language_id_with_overrides(id, None)
    }

    /// Create a Syntax from an LSP language ID with optional highlight query overrides.
    pub fn new_from_language_id_with_overrides(
        id: &str,
        overrides: Option<&std::collections::HashMap<String, String>>,
    ) -> Option<Self> {
        let lang = SyntaxLanguage::from_language_id(id)?;
        let override_query = overrides
            .and_then(|m| m.get(lang.language_id()))
            .map(|s| s.as_str());
        Some(Self::new_for_language_with_query(lang, override_query))
    }
}

impl Syntax {
    pub fn language(&self) -> SyntaxLanguage {
        self.language
    }

    /// The LSP-style language identifier (e.g. `"rust"`, `"lua"`) this
    /// `Syntax` was built for.
    pub fn language_id(&self) -> &'static str {
        self.language.language_id()
    }

    /// The most recently produced tree-sitter parse tree, if any parse has
    /// happened yet. Callers must not hand out anything derived from this
    /// tree that outlives the current call.
    pub fn tree(&self) -> Option<&Tree> {
        self.last_tree.as_ref()
    }

    /// The tree-sitter `Language` this `Syntax` parses with — needed to
    /// compile an ad hoc plugin-supplied query, since the built-in
    /// `self.query` only covers the highlight query baked in at construction.
    pub fn ts_language(&self) -> Language {
        self.language.ts_language()
    }

    pub fn parse(&mut self, text: &str) -> Vec<(usize, usize, String)> {
        self.reparse(text);
        self.extract_highlights(text)
    }

    /// Re-parse the text without extracting highlights, reusing the
    /// previous tree via [`reparse_incremental`](Self::reparse_incremental)
    /// when possible. This is the method `parse()` uses; prefer
    /// `reparse_incremental` directly when you need to know *what* changed
    /// (e.g. to patch a cached highlight set instead of re-extracting from
    /// scratch), or when the budget matters — e.g.
    /// [`SyntaxReparseOutcome::Stale`], which this discards.
    pub fn reparse(&mut self, text: &str) -> SyntaxReparseOutcome {
        self.reparse_incremental(text)
    }

    /// Re-parse `text`, reusing the previous tree whenever possible.
    ///
    /// There is no explicit edit event threaded in from the buffer's
    /// mutation call sites, so the [`InputEdit`] tree-sitter needs is
    /// reconstructed by diffing the previous full text against the new one
    /// (longest common prefix/suffix — see [`compute_edit`]). That keeps
    /// this correct no matter which of a host's many edit paths (typing,
    /// delete, replace, undo/redo, paste, multi-cursor, macros) produced
    /// the new text, at the cost of an O(file) byte comparison — orders of
    /// magnitude cheaper than the O(file) tree-sitter parse + highlight
    /// query it replaces.
    ///
    /// Falls back to a full `parser.parse(text, None)` when there's no
    /// previous tree/text to diff against (first parse for this `Syntax`).
    pub fn reparse_incremental(&mut self, text: &str) -> SyntaxReparseOutcome {
        self.reparse_incremental_owned(text.to_string())
    }

    /// Same as [`Self::reparse_incremental`], but takes the new text by
    /// value instead of borrowing it.
    ///
    /// A host that already owns the new text outright (e.g. undo/redo
    /// restoring a snapshot's own `String`, rather than borrowing one it
    /// doesn't own) hands it straight to [`Self::last_text`] on the
    /// incremental path with no further copy — `reparse_incremental`'s
    /// `&str` has to make one (`text.to_string()`, right above) precisely
    /// because it doesn't own what it was given.
    pub fn reparse_incremental_owned(&mut self, text: String) -> SyntaxReparseOutcome {
        let Some(old_text) = self.last_text.as_deref() else {
            return self.full_reparse(text);
        };
        let Some(edit) = compute_edit(old_text, &text) else {
            self.stats.unchanged_parses += 1;
            return SyntaxReparseOutcome::Unchanged;
        };
        self.reparse_with_edit(text, edit)
    }

    /// Applies `edit` — the same [`Edit`] the host just applied to its own
    /// buffer — to this `Syntax`'s copy of the text, and reparses
    /// incrementally.
    ///
    /// The [`InputEdit`] tree-sitter needs is derived from `edit` exactly
    /// (no text diff), so the cost is the edit's own size plus the
    /// incremental parse. Before any parse the text is the empty buffer, so
    /// a fresh `Syntax` can be fed a document as one `Edit::Insert` at
    /// `0:0`.
    ///
    /// # Errors
    /// Returns [`EditError`] if `edit` names a position outside the current
    /// text; nothing is reparsed and the text is unchanged.
    pub fn apply_edit(&mut self, edit: &Edit) -> Result<SyntaxReparseOutcome, EditError> {
        let old_text = self.last_text.take().unwrap_or_default();
        let (input_edit, new_text) = match input_edit_for(&old_text, edit) {
            Ok(applied) => applied,
            Err(err) => {
                self.last_text = Some(old_text);
                return Err(err);
            }
        };
        if self.last_tree.is_none() {
            return Ok(self.full_reparse(new_text));
        }
        if input_edit.start_byte == input_edit.old_end_byte
            && input_edit.start_byte == input_edit.new_end_byte
        {
            self.last_text = Some(new_text);
            self.stats.unchanged_parses += 1;
            return Ok(SyntaxReparseOutcome::Unchanged);
        }
        Ok(self.reparse_with_edit(new_text, input_edit))
    }

    /// The text of the most recent parse, or `None` before the first one.
    pub fn text(&self) -> Option<&str> {
        self.last_text.as_deref()
    }

    /// `true` once a parse ran out of its [`Self::parse_budget`] and was
    /// cancelled ([`SyntaxReparseOutcome::Stale`]). While `true`,
    /// [`Self::text`] is current but [`Self::tree`] is the previous tree
    /// with every pending edit applied via `tree.edit()`, not reparsed;
    /// [`Self::node_at`], [`Self::enclosing_scopes`],
    /// [`Self::children_of_scope`], [`Self::top_level_scopes`] and
    /// [`Self::fold_range_at`] each document what they return in that
    /// state. Call [`Self::continue_parse`] to make progress on it.
    pub fn is_stale(&self) -> bool {
        self.pending.is_some()
    }

    /// How long one parse attempt may run before it is cancelled, leaving
    /// this `Syntax` stale — `None` if the budget is off (every parse
    /// always runs to completion). Applies to every reparse entry point,
    /// including the very first parse of a new `Syntax`. Defaults to
    /// [`DEFAULT_PARSE_BUDGET`].
    pub fn parse_budget(&self) -> Option<Duration> {
        self.budget
    }

    /// Sets [`Self::parse_budget`]. Takes effect on the next parse
    /// attempt; a parse already in flight when this is called is
    /// unaffected (there isn't one — every entry point here runs to
    /// completion or cancellation before returning).
    pub fn set_parse_budget(&mut self, budget: Option<Duration>) {
        self.budget = budget;
    }

    /// Overrides the clock [`Self::parse_budget`] is measured against —
    /// see [`ParseClock`]. Mainly for tests, which need the budget to
    /// expire on a deterministic step count rather than wall time.
    pub fn set_parse_clock(&mut self, clock: Box<dyn ParseClock>) {
        self.clock = clock;
    }

    /// Gives a parse that ran out of its budget ([`Self::is_stale`] is
    /// `true`) one more bounded slice to finish in. tree-sitter resumes
    /// exactly where the cancelled attempt left off — the same position
    /// in the same text, not from scratch — so a pathological file that
    /// needs several slices to finish still makes forward progress on
    /// every call; see `Parser::reset`'s own doc for the resume contract
    /// this relies on (nothing here calls it, which is what keeps the
    /// resume alive across calls).
    ///
    /// Returns the same [`SyntaxReparseOutcome::Full`]/
    /// [`SyntaxReparseOutcome::Incremental`] a budget-free parse of the
    /// current text would have produced, once it actually finishes within
    /// this call's own budget; [`SyntaxReparseOutcome::Stale`] again if it
    /// still needs another slice. A no-op
    /// [`SyntaxReparseOutcome::Unchanged`] when nothing is pending.
    pub fn continue_parse(&mut self) -> SyntaxReparseOutcome {
        let Some(pending) = self.pending.take() else {
            return SyntaxReparseOutcome::Unchanged;
        };
        let text = self.last_text.take().unwrap_or_default();
        self.try_parse(text, pending.edit, (pending.seed_start, pending.seed_end))
    }

    /// Highlights of the most recent parse, split per line: element `i` is
    /// line `i`'s spans, with byte offsets relative to the start of that
    /// line (the shape the editor primitive paints from). A capture that
    /// spans several lines contributes one span per line it covers; the
    /// newline itself is never inside a span. Spans keep query order, so a
    /// later span over the same bytes is the more specific capture.
    ///
    /// Always has one entry per line of [`Syntax::text`] (one empty line
    /// before the first parse).
    pub fn line_highlights(&self) -> Vec<Vec<HighlightSpan>> {
        let text = self.last_text.as_deref().unwrap_or("");
        split_into_lines(text, &self.extract_highlights(text))
    }

    /// Highlights for just lines `[start_line, end_line)` — e.g. a render
    /// path's own visible viewport, not the whole document. Element `i` is
    /// line `start_line + i`'s spans, same shape as [`Self::line_highlights`]
    /// otherwise; always has exactly `end_line - start_line` entries, padded
    /// with empty lines if `end_line` runs past the document's own line
    /// count.
    ///
    /// Queries [`Self::extract_highlights_range`] over just that window's
    /// byte range instead of [`Self::extract_highlights`]'s whole-document
    /// sweep, and memoizes the result against this `Syntax`'s edit version:
    /// a repeat call for the same window on a tree that hasn't reparsed
    /// since (an unedited, unscrolled frame — most of them) is a clone of
    /// the last result, not another tree-sitter query.
    pub fn visible_line_highlights(
        &self,
        start_line: usize,
        end_line: usize,
    ) -> Vec<Vec<HighlightSpan>> {
        if let Some(cached) = self.visible_cache.borrow().as_ref() {
            if cached.version == self.version
                && cached.start_line == start_line
                && cached.end_line == end_line
            {
                return cached.lines.clone();
            }
        }
        let text = self.last_text.as_deref().unwrap_or("");
        let start_byte = byte_for_pos(text, Pos::new(start_line, 0)).unwrap_or(text.len());
        let end_byte = byte_for_pos(text, Pos::new(end_line, 0)).unwrap_or(text.len());
        let captures = self.extract_highlights_range(text, start_byte, end_byte);
        let lines = split_into_lines_range(
            text,
            &captures,
            start_byte,
            end_byte,
            end_line.saturating_sub(start_line),
        );
        *self.visible_cache.borrow_mut() = Some(VisibleHighlightCache {
            version: self.version,
            start_line,
            end_line,
            lines: lines.clone(),
        });
        lines
    }

    /// Incremental reparse of `text` against the previous tree, given the
    /// [`InputEdit`] that turns the previous text into `text`. Mutates the
    /// tree in place via `tree.edit()` whether or not a parse was already
    /// pending on it — [`Tree::edit`] composes correctly across several
    /// calls with no reparse in between, the same guarantee
    /// [`Self::reparse_with_edits_from_chunks`]'s own multi-edit loop
    /// relies on — then attempts (or re-attempts, if this edit lands on
    /// top of an already-stale parse) a budgeted parse of the result.
    fn reparse_with_edit(&mut self, owned_text: String, edit: InputEdit) -> SyntaxReparseOutcome {
        if self.last_tree.is_none() {
            return self.full_reparse(owned_text);
        }
        self.last_tree.as_mut().unwrap().edit(&edit);
        if self.pending.is_some() {
            // The pending attempt was reading the *previous* text; this
            // edit changes it, so that in-flight read position is no
            // longer valid to resume from. Starting over is still an
            // incremental parse — the tree above already has every
            // pending edit (including this one) applied — just not a
            // resume of the cancelled attempt's own read position.
            self.parser.reset();
        }
        let prior_seed = self
            .pending
            .take()
            .map(|p| shift_seed_through_edit((p.seed_start, p.seed_end), &edit));
        let seed = widen_seed(prior_seed, (edit.start_byte, edit.new_end_byte));
        self.try_parse(owned_text, Some(edit), seed)
    }

    /// Reparses against a text source that hands back its content lazily,
    /// one chunk at a time, through tree-sitter's own `parse_with_options`
    /// callback — the shape a rope-backed buffer (`ropey::Rope`) offers
    /// through its internal chunks, with no upfront whole-document copy —
    /// rather than requiring the caller to first assemble the whole new
    /// text into one contiguous `String`.
    ///
    /// `edits` are the exact [`InputEdit`]s that turn this `Syntax`'s
    /// current tree into the text `chunk_at`/`new_len` describe, each
    /// already in the order [`Tree::edit`] needs: a redo's own recorded
    /// forward edits, in their original order, or an undo's recorded
    /// forward edits each run through [`invert_edit`] and taken in
    /// *reverse* order. Every one of them is applied to the tree (cheap —
    /// an `O(1)` offset adjustment, no text touched) before the single
    /// reparse that follows, so an undo/redo step grouping several edits
    /// pays for one incremental reparse, not one per edit in the group.
    ///
    /// `chunk_at(i)` returns a nonempty slice of the new text starting at
    /// byte offset `i`, of any length, or `""` at or past `new_len`.
    /// Falls back to a full reparse — still read through `chunk_at`
    /// instead of a `String` — when there is no previous tree to edit.
    /// `edits` empty is a no-op [`SyntaxReparseOutcome::Unchanged`]: there
    /// is nothing to feed the tree, and the text is therefore unchanged
    /// too (this `Syntax`'s own contract, matching every other reparse
    /// entry point here).
    pub fn reparse_with_edits_from_chunks<'a, F>(
        &mut self,
        edits: &[InputEdit],
        new_len: usize,
        mut chunk_at: F,
    ) -> SyntaxReparseOutcome
    where
        F: FnMut(usize) -> &'a str,
    {
        if edits.is_empty() {
            self.stats.unchanged_parses += 1;
            return SyntaxReparseOutcome::Unchanged;
        }
        // Collected up front rather than after the parse attempt (as a
        // successful one always needed this anyway, just later): a
        // budgeted attempt can be cancelled, and `last_text` has to stay
        // current — see `SyntaxReparseOutcome::Stale` — whether or not
        // this call's own parse actually finishes.
        let owned_text = Self::collect_chunks(new_len, &mut chunk_at);
        if self.last_tree.is_none() {
            return self.full_reparse(owned_text);
        }
        let old_tree = self.last_tree.as_mut().unwrap();
        for edit in edits {
            old_tree.edit(edit);
        }
        if self.pending.is_some() {
            self.parser.reset();
        }
        // A single edit gets the same tight seed `reparse_with_edit` uses;
        // several edits were each expressed in their own, progressively
        // shifted coordinate frame (see `invert_edit`'s own doc), so
        // combining their byte ranges into one meaningful seed isn't
        // simple arithmetic. The widening below only ever grows a seed,
        // never shrinks it, so starting from the whole text is still
        // correct for a multi-edit step — just coarser than a single
        // edit's own tight bound.
        let this_seed = match edits {
            [one] => (one.start_byte, one.new_end_byte),
            _ => (0, new_len),
        };
        // `edits` is in `Tree::edit` order, so each one's own frame is the
        // previous one's own output frame (see this method's own doc) —
        // shifting a prior pending seed through them in the same order
        // walks it all the way from whatever frame it was recorded in up
        // to `this_seed`'s own frame, the same way `reparse_with_edit`
        // does for its single edit.
        let mut prior_seed = self.pending.take().map(|p| (p.seed_start, p.seed_end));
        for edit in edits {
            if let Some(s) = prior_seed {
                prior_seed = Some(shift_seed_through_edit(s, edit));
            }
        }
        let seed = widen_seed(prior_seed, this_seed);
        self.try_parse(owned_text, Some(edits[0]), seed)
    }

    /// Assembles `len` bytes of text by draining `chunk_at` from byte `0`
    /// — the one place [`Self::reparse_with_edits_from_chunks`] still
    /// pays an `O(len)` copy, for [`Self::last_text`]: every other
    /// `Syntax` method (`extract_highlights`, `node_at`, …) needs the
    /// text as one contiguous `&str`, so maintaining it is unavoidable
    /// regardless of how the parse itself read its input.
    fn collect_chunks<'a, F: FnMut(usize) -> &'a str>(len: usize, chunk_at: &mut F) -> String {
        let mut text = String::with_capacity(len);
        let mut i = 0;
        while i < len {
            let chunk = chunk_at(i);
            if chunk.is_empty() {
                break;
            }
            text.push_str(chunk);
            i += chunk.len();
        }
        text
    }

    /// Shared tail of [`Self::reparse_with_edit`]/
    /// [`Self::reparse_with_edits_from_chunks`] once both have a
    /// freshly-parsed `new_tree`: widens `rehighlight_seed` to a
    /// structurally safe boundary and commits the new tree/text/stats.
    /// See [`SyntaxReparseOutcome::Incremental`] for what the widening
    /// guards against.
    fn finish_incremental(
        &mut self,
        old_tree: Tree,
        new_tree: Tree,
        owned_text: String,
        edit: InputEdit,
        rehighlight_seed: (usize, usize),
    ) -> SyntaxReparseOutcome {
        let text = owned_text.as_str();
        let (mut rehighlight_start, mut rehighlight_end) = rehighlight_seed;
        for r in old_tree.changed_ranges(&new_tree) {
            rehighlight_start = rehighlight_start.min(r.start_byte);
            rehighlight_end = rehighlight_end.max(r.end_byte);
        }
        rehighlight_start = rehighlight_start.min(text.len());
        rehighlight_end = rehighlight_end.clamp(rehighlight_start, text.len());

        // `changed_ranges` alone is not a reliable bound to patch a cached
        // highlight set against — confirmed by direct experiment (not
        // just inference), in two different ways:
        //
        // 1. Around a parse ERROR: a capture whose span visibly grew (a
        //    `property` identifier extended by an insertion landing
        //    exactly on its old boundary) produced an *empty*
        //    `changed_ranges()` when the surrounding construct had a
        //    syntax error — as code typically does mid-edit (e.g. a
        //    momentarily-unclosed bracket).
        // 2. Even on well-formed code: removing a statement separator
        //    (`;`) that let two previously-separate tokens merge into one
        //    (`pri` + `ntln!(...)` → `println!(...)`) also produced an
        //    empty `changed_ranges()`.
        //
        // In both cases the incrementally-parsed tree itself was still
        // byte-for-byte correct (confirmed against a fresh full parse) —
        // this is a `changed_ranges` reporting gap for boundary-adjacent
        // merges, not a parsing bug — but a caller patching a cached
        // highlight set from `changed_ranges` alone would miss the
        // boundary move either way.
        //
        // Rather than chase further leaf-level special cases, widen to a
        // structurally safe boundary instead: the *top-level construct*
        // (the direct child of the tree root) containing the edit. A
        // boundary-adjacent merge can only ever pull in content from
        // within that same construct — pulling a sibling top-level item's
        // content across its own boundary would itself be a top-level
        // restructuring, which isn't what either confirmed gap above
        // was (both stayed within one statement). This is far coarser
        // than the true minimal "safe" range, but it's a boundary that's
        // cheap to prove safe, and still a large improvement over the
        // whole file on anything but a single giant top-level item.
        if let Some(mut node) = new_tree
            .root_node()
            .descendant_for_byte_range(rehighlight_start, rehighlight_end)
        {
            while let Some(parent) = node.parent() {
                if parent.parent().is_none() {
                    break; // `parent` is the root; `node` is the top-level item.
                }
                node = parent;
            }
            rehighlight_start = rehighlight_start.min(node.start_byte());
            rehighlight_end = rehighlight_end.max(node.end_byte());
        } else {
            // No enclosing node found at all (shouldn't normally happen) —
            // fall back to the whole file rather than trust a narrow,
            // unvalidated window.
            rehighlight_start = 0;
            rehighlight_end = text.len();
        }

        // Belt and suspenders: even "top-level item" isn't a safe boundary
        // once error recovery is involved — confirmed by direct
        // experiment, a heavily-malformed buffer (missing parens on a
        // function signature, among other damage) fragmented what should
        // be one function body into several adjacent top-level items, and
        // an edit went on to *merge two of those fragments* across what
        // the top-level climb above treated as a hard boundary. There is
        // no bounded-size window that's provably safe once the parse
        // state contains an error anywhere — error recovery can
        // desync arbitrarily far from the actual edit point — so treat
        // any error in the whole tree (a cheap, cached O(1) check, not a
        // traversal) as a signal to just re-highlight everything. This
        // only costs anything while the buffer has a syntax error
        // *anywhere* (not even necessarily near the cursor); well-formed
        // code — the common case, where a keystroke must not cost a full
        // re-extraction — is unaffected.
        if new_tree.root_node().has_error() {
            rehighlight_start = 0;
            rehighlight_end = text.len();
        }

        self.last_tree = Some(new_tree);
        // Moves the already-owned `owned_text` in directly — it's exactly
        // the text just parsed, so there is nothing left to copy here (the
        // `let text = owned_text.as_str();` reborrow above never took
        // ownership away from it).
        self.last_text = Some(owned_text);
        self.version += 1;
        self.stats.incremental_parses += 1;
        SyntaxReparseOutcome::Incremental {
            edit,
            rehighlight_start,
            rehighlight_end,
        }
    }

    /// A from-scratch parse (no previous tree to reuse): the first parse
    /// of a new `Syntax`, or an edit landing with no tree at all —
    /// because none has ever completed yet (including when the very
    /// first attempt is itself the one still pending — see
    /// [`SyntaxReparseOutcome::Stale`]).
    fn full_reparse(&mut self, text: String) -> SyntaxReparseOutcome {
        if self.pending.is_some() {
            // Abandon the previous (first-parse) attempt's resume state —
            // same reasoning as `reparse_with_edit`'s own `reset()` call —
            // rather than resume reading text this attempt no longer owns.
            self.parser.reset();
            self.pending = None;
        }
        self.try_parse(text, None, (0, 0))
    }

    /// Attempts one budgeted parse of `text`, reusing `self.last_tree` if
    /// present (already `tree.edit()`-ed for every edit up to and
    /// including `edit`, by every caller above) as the incremental reuse
    /// baseline, or starting fresh if not (the first parse of a new
    /// `Syntax`, or one that never completed one).
    ///
    /// `edit` is `None` exactly when `self.last_tree` is `None` too —
    /// there is nothing to report as `SyntaxReparseOutcome::Incremental`'s
    /// own `edit` field, so a successful attempt resolves to
    /// [`SyntaxReparseOutcome::Full`] instead. `seed` is the rehighlight
    /// bound [`Self::finish_incremental`] widens from; unused when there
    /// is no previous tree.
    ///
    /// Shared by every reparse entry point and by [`Self::continue_parse`]
    /// — the same call, whether this is a parse's first attempt or a
    /// resume of one already cancelled once: tree-sitter itself tells
    /// `self.parser` apart (see `Parser::reset`'s own doc), not anything
    /// here.
    fn try_parse(
        &mut self,
        text: String,
        edit: Option<InputEdit>,
        seed: (usize, usize),
    ) -> SyntaxReparseOutcome {
        let old_tree_ref = self.last_tree.as_ref();
        let budget = self.budget;
        let bytes = text.as_bytes();
        let len = bytes.len();
        // Raw bytes, not `&str`: tree-sitter may seek to any byte offset,
        // and handing it bytes means an offset that is not a char boundary
        // can neither panic nor silently end the input early.
        let mut read = |i: usize, _point: Point| -> &[u8] { bytes.get(i..len).unwrap_or(&[]) };
        self.clock.start();
        let clock = &mut *self.clock;
        let mut progress = |_state: &ParseState| -> ControlFlow<()> {
            match budget {
                Some(limit) if clock.elapsed() >= limit => ControlFlow::Break(()),
                _ => ControlFlow::Continue(()),
            }
        };
        let options = budget.map(|_| ParseOptions::new().progress_callback(&mut progress));
        let new_tree = self
            .parser
            .parse_with_options(&mut read, old_tree_ref, options);
        match new_tree {
            Some(new_tree) => {
                self.pending = None;
                match self.last_tree.take() {
                    Some(old_tree) => self.finish_incremental(
                        old_tree,
                        new_tree,
                        text,
                        edit.expect("an old tree implies the edit that produced it"),
                        seed,
                    ),
                    None => {
                        self.last_tree = Some(new_tree);
                        self.last_text = Some(text);
                        self.version += 1;
                        self.stats.full_parses += 1;
                        SyntaxReparseOutcome::Full
                    }
                }
            }
            None => {
                // Cancelled: `self.last_tree` (if any) is already
                // `tree.edit()`-ed for `edit` by the caller, so it stays
                // exactly where it is as the stale placeholder; the text
                // is current either way.
                self.last_text = Some(text);
                self.pending = Some(PendingParse {
                    edit,
                    seed_start: seed.0,
                    seed_end: seed.1,
                });
                self.version += 1;
                SyntaxReparseOutcome::Stale { edit }
            }
        }
    }

    /// Running counters of how reparses so far were satisfied: full,
    /// incremental, or skipped because nothing changed. See [`SyntaxStats`].
    pub fn stats(&self) -> SyntaxStats {
        self.stats
    }

    /// A capture's `[start, end)` byte range, as reported to callers of
    /// [`Self::extract_highlights`]/[`Self::extract_highlights_range`].
    ///
    /// A completed tree's ranges are used as-is. While [`Self::is_stale`],
    /// the tree is the previous one with the pending edits applied via
    /// `tree.edit()`, so a range is clamped to `text`'s length and each end
    /// rounded down to a char boundary; a range that becomes empty is
    /// dropped (`None`). A host can then slice `text` with any span it is
    /// given, stale or not.
    fn capture_bounds(&self, text: &str, start: usize, end: usize) -> Option<(usize, usize)> {
        if !self.is_stale() {
            return Some((start, end));
        }
        let floor = |mut i: usize| {
            i = i.min(text.len());
            while !text.is_char_boundary(i) {
                i -= 1;
            }
            i
        };
        let (start, end) = (floor(start), floor(end));
        (start < end).then_some((start, end))
    }

    /// Extract highlights from the most recent parse tree.
    /// This is the expensive part — O(number of captures in the file).
    pub fn extract_highlights(&self, text: &str) -> Vec<(usize, usize, String)> {
        let tree = match &self.last_tree {
            Some(t) => t,
            None => return Vec::new(),
        };
        let mut cursor = QueryCursor::new();
        let mut highlights = Vec::new();

        let mut matches = cursor.matches(&self.query, tree.root_node(), text.as_bytes());

        while let Some(m) = matches.next() {
            for capture in m.captures {
                let Some((start, end)) =
                    self.capture_bounds(text, capture.node.start_byte(), capture.node.end_byte())
                else {
                    continue;
                };
                let capture_name = self.query.capture_names()[capture.index as usize].to_string();
                highlights.push((start, end, capture_name));
            }
        }

        highlights
    }

    /// Extract highlights only for a byte range (e.g. visible viewport).
    /// Much faster than full extraction for large files.
    pub fn extract_highlights_range(
        &self,
        text: &str,
        start_byte: usize,
        end_byte: usize,
    ) -> Vec<(usize, usize, String)> {
        let tree = match &self.last_tree {
            Some(t) => t,
            None => return Vec::new(),
        };
        let mut cursor = QueryCursor::new();
        cursor.set_byte_range(start_byte..end_byte);
        let mut highlights = Vec::new();

        let mut matches = cursor.matches(&self.query, tree.root_node(), text.as_bytes());

        while let Some(m) = matches.next() {
            for capture in m.captures {
                let Some((start, end)) =
                    self.capture_bounds(text, capture.node.start_byte(), capture.node.end_byte())
                else {
                    continue;
                };
                let capture_name = self.query.capture_names()[capture.index as usize].to_string();
                highlights.push((start, end, capture_name));
            }
        }

        highlights
    }

    /// Walk the tree-sitter parse tree upward from the given cursor position
    /// and return the chain of enclosing scope-defining nodes (outermost first).
    pub fn enclosing_scopes(&self, text: &str, line: usize, col: usize) -> Vec<BreadcrumbSymbol> {
        // The stale tree's positions don't necessarily agree with `text`
        // near the pending edit, so a breadcrumb trail built from it could
        // name the wrong scope. Empty — same as "nothing parsed yet" — is
        // always safe; a fresh non-empty trail resumes once
        // `Syntax::continue_parse` finishes.
        if self.is_stale() {
            return vec![];
        }
        let tree = match self.last_tree.as_ref() {
            Some(t) => t,
            None => return vec![],
        };
        let point = Point::new(line, col);
        let node = match tree.root_node().descendant_for_point_range(point, point) {
            Some(n) => n,
            None => return vec![],
        };

        let scope_kinds = self.language.scope_kinds();
        if scope_kinds.is_empty() {
            return vec![];
        }

        let mut result = Vec::new();
        let mut cur = Some(node);
        while let Some(n) = cur {
            let kind = n.kind();
            if scope_kinds.contains(&kind) {
                let name = Self::extract_node_name(&n, text);
                if !name.is_empty() {
                    let start = n.start_position();
                    result.push(BreadcrumbSymbol {
                        name,
                        kind: kind.to_string(),
                        line: start.row,
                        col: start.column,
                    });
                }
            }
            cur = n.parent();
        }
        result.reverse();
        result
    }

    /// The foldable range headed by `line`, if the parse tree has one —
    /// what an editor's `za`/`zf`/gutter-click reaches for once nothing is
    /// already folded there (see `quadraui_editor::view::folds::View::toggle_fold`).
    /// `None` either when this language defines no foldable node kinds
    /// ([`language::SyntaxLanguage::fold_node_kinds`]), nothing has been
    /// parsed yet, or no foldable node *starts* on `line` with at least
    /// one more source line inside it.
    ///
    /// Finds the smallest node enclosing the *end* of `line` — not its
    /// start — and walks upward through its ancestors — the same
    /// traversal [`Self::enclosing_scopes`] uses — stopping at the first
    /// (innermost) one whose own kind is foldable and whose
    /// `start_position.row` is exactly `line`. The end of the line, rather
    /// than its first column, is what actually lands inside a header's own
    /// opening construct: the token that opens a foldable body (`{`, `[`,
    /// a markdown heading's text) is typically the *last* thing on its
    /// header line, with everything to its left — indentation, a key, a
    /// `:` — still belonging to an outer node that starts on an earlier
    /// row. Reads straight off this `Syntax`'s current tree — already kept
    /// incrementally up to date by
    /// [`Self::apply_edit`]/[`Self::reparse_incremental`] — rather than
    /// scanning or caching a separate fold-range list, so a keystroke
    /// anywhere in a large file costs this one bounded tree descent, not a
    /// whole-document recompute.
    pub fn fold_range_at(&self, line: usize) -> Option<(usize, usize)> {
        if self.language.fold_node_kinds().is_empty() {
            return None;
        }
        // Same reasoning as `enclosing_scopes`: while stale, the tree's
        // own positions can disagree with `line` (measured against the
        // current, already-edited text), so no fold range is reported
        // until `Syntax::continue_parse` catches the tree back up.
        if self.is_stale() {
            return None;
        }
        let tree = self.last_tree.as_ref()?;
        let text = self.last_text.as_deref().unwrap_or("");
        let point = line_end_point(text, line)?;
        fold_range_in_tree(tree, self.language, line, point)
    }

    /// Whether this `Syntax`'s language uses leading whitespace itself to
    /// carry structure (Python, YAML —
    /// [`language::SyntaxLanguage::preserves_indent_depth`]), so a
    /// re-indenter (`quadraui_editor`'s own, behind `EditorWidget`'s `=`)
    /// must never change a line's depth, only which characters express it.
    pub fn preserves_indent_depth(&self) -> bool {
        self.language.preserves_indent_depth()
    }

    /// Per-line indent depth for every line in `start_line..=end_line`,
    /// each entry `Some(depth)` (in indent levels, not columns — the
    /// caller multiplies by its own `'shiftwidth'`) or `None` for a line
    /// inside a multi-line string/comment/fenced-code-block that starts
    /// on an earlier line, which a re-indenter leaves untouched rather
    /// than reflow. Returns `None` for the whole range when this language
    /// has no [`language::SyntaxLanguage::indent_node_kinds`] table,
    /// nothing has parsed yet, the tree is stale, or the smallest node
    /// spanning the whole range itself contains a parse error — a
    /// re-indenter falls back to its own bracket heuristic rather than
    /// trust a broken parse to mean anything.
    ///
    /// Walks from the smallest node at each line's first non-blank column
    /// up through its ancestors, counting one level per enclosing
    /// [`language::SyntaxLanguage::indent_node_kinds`] container that
    /// starts on an earlier line — except the innermost one a line's own
    /// leading token happens to *close* (its own span ending exactly
    /// where that container's does), so a line that is only a closing
    /// delimiter (`}`, `)`, `]`, `</div>`) lands back at its opener's own
    /// depth instead of one deeper.
    pub fn indent_depths(&self, start_line: usize, end_line: usize) -> Option<Vec<Option<usize>>> {
        let kinds = self.language.indent_node_kinds();
        if kinds.is_empty() || self.is_stale() {
            return None;
        }
        let tree = self.last_tree.as_ref()?;
        let text = self.last_text.as_deref().unwrap_or("");
        let start_point = line_start_point(text, start_line)?;
        let end_point = line_end_point(text, end_line)?;
        let span = tree
            .root_node()
            .descendant_for_point_range(start_point, end_point)?;
        if span.has_error() {
            return None;
        }
        Some(
            (start_line..=end_line)
                .map(|line| indent_depth_at_line(tree, kinds, text, line))
                .collect(),
        )
    }

    /// Which lines in `start_line..=end_line` sit inside a multi-line
    /// string/comment/fenced-code-block that started on an earlier line —
    /// for a depth-preserving language ([`Self::preserves_indent_depth`]),
    /// whose own [`Self::indent_depths`] has no container table to report
    /// the same thing through (Python/YAML indent by whitespace alone, not
    /// nested containers). `None` under the same conditions
    /// [`Self::indent_depths`] falls back for: nothing parsed yet, a stale
    /// tree, or a parse error touching the range.
    pub fn opaque_content_lines(&self, start_line: usize, end_line: usize) -> Option<Vec<bool>> {
        if self.is_stale() {
            return None;
        }
        let tree = self.last_tree.as_ref()?;
        let text = self.last_text.as_deref().unwrap_or("");
        let start_point = line_start_point(text, start_line)?;
        let end_point = line_end_point(text, end_line)?;
        let span = tree
            .root_node()
            .descendant_for_point_range(start_point, end_point)?;
        if span.has_error() {
            return None;
        }
        Some(
            (start_line..=end_line)
                .map(|line| {
                    line_first_non_blank_point(text, line).is_some_and(|point| {
                        tree.root_node()
                            .descendant_for_point_range(point, point)
                            .is_some_and(|leaf| is_opaque_ancestor(leaf, line))
                    })
                })
                .collect(),
        )
    }

    /// A [`FoldTree`] over this `Syntax`'s current parse tree, or `None`
    /// before any parse. Cheap: a tree-sitter `Tree` clone shares the
    /// original's nodes, so a caller can keep one across a call that
    /// mutates the document this `Syntax` is attached to and answer
    /// [`FoldTree::fold_range_at`] later, only if it turns out to need it.
    pub fn fold_tree(&self) -> Option<FoldTree> {
        Some(FoldTree {
            tree: self.last_tree.clone()?,
            language: self.language,
        })
    }

    /// Extract a human-readable name from a scope node.
    fn extract_node_name(node: &tree_sitter::Node, text: &str) -> String {
        // Try `name` field first (works for most node kinds)
        if let Some(name_node) = node.child_by_field_name("name") {
            return text[name_node.byte_range()].to_string();
        }
        // For impl_item: look for a type child (the type being implemented)
        if node.kind() == "impl_item" {
            if let Some(type_node) = node.child_by_field_name("type") {
                return text[type_node.byte_range()].to_string();
            }
        }
        // Fallback: scan children for an identifier-like node
        for i in 0..node.child_count() {
            if let Some(child) = node.child(i as u32) {
                let k = child.kind();
                if k == "identifier"
                    || k == "type_identifier"
                    || k == "field_identifier"
                    || k == "constant"
                    || k == "property_identifier"
                {
                    return text[child.byte_range()].to_string();
                }
                // SQL names its objects through an `object_reference`
                // (optionally schema-qualified); its `name` is the object.
                if k == "object_reference" {
                    if let Some(name_node) = child.child_by_field_name("name") {
                        return text[name_node.byte_range()].to_string();
                    }
                }
            }
        }
        String::new()
    }
}

impl Syntax {
    /// Find all direct scope-defining children of the scope node that starts
    /// at `parent_line`.  Returns sibling symbols at one level of nesting.
    /// Used as a tree-sitter fallback when LSP is unavailable.
    pub fn children_of_scope(&self, text: &str, parent_line: usize) -> Vec<BreadcrumbSymbol> {
        // Same reasoning as `enclosing_scopes`: a stale tree's positions
        // aren't trustworthy against `text`/`parent_line` yet.
        if self.is_stale() {
            return vec![];
        }
        let tree = match self.last_tree.as_ref() {
            Some(t) => t,
            None => return vec![],
        };
        let scope_kinds = self.language.scope_kinds();
        if scope_kinds.is_empty() {
            return vec![];
        }

        // Find the scope node at parent_line by walking the tree
        let point = tree_sitter::Point::new(parent_line, 0);
        let target = match tree.root_node().descendant_for_point_range(point, point) {
            Some(n) => n,
            None => return vec![],
        };

        // Walk up to find the actual scope node at this line
        let mut scope_node = None;
        let mut cur = Some(target);
        while let Some(n) = cur {
            if scope_kinds.contains(&n.kind()) && n.start_position().row == parent_line {
                scope_node = Some(n);
                break;
            }
            cur = n.parent();
        }

        let parent = match scope_node {
            Some(n) => n,
            None => return vec![],
        };

        // Walk all descendants looking for direct child scopes
        let mut result = Vec::new();
        Self::collect_child_scopes(&parent, text, scope_kinds, &mut result);
        result
    }

    /// Find all top-level scope-defining nodes in the file.
    pub fn top_level_scopes(&self, text: &str) -> Vec<BreadcrumbSymbol> {
        // Same reasoning as `enclosing_scopes`: a stale tree's positions
        // aren't trustworthy against `text` yet.
        if self.is_stale() {
            return vec![];
        }
        let tree = match self.last_tree.as_ref() {
            Some(t) => t,
            None => return vec![],
        };
        let scope_kinds = self.language.scope_kinds();
        if scope_kinds.is_empty() {
            return vec![];
        }

        let root = tree.root_node();
        let wrappers = self.language.top_level_wrapper_kinds();
        // A top-level wrapper node (SQL's `statement`) stands in for its
        // single child, so look through it.
        let top_level = (0..root.child_count())
            .filter_map(|i| root.child(i as u32))
            .map(|child| {
                if wrappers.contains(&child.kind()) {
                    child.named_child(0).unwrap_or(child)
                } else {
                    child
                }
            });
        let mut result = Vec::new();
        for child in top_level {
            if scope_kinds.contains(&child.kind()) {
                let name = Self::extract_node_name(&child, text);
                if !name.is_empty() {
                    let start = child.start_position();
                    result.push(BreadcrumbSymbol {
                        name,
                        kind: child.kind().to_string(),
                        line: start.row,
                        col: start.column,
                    });
                }
            }
        }
        result
    }

    /// Collect direct child scope nodes (one level deep) of a parent node.
    fn collect_child_scopes(
        parent: &tree_sitter::Node,
        text: &str,
        scope_kinds: &[&str],
        out: &mut Vec<BreadcrumbSymbol>,
    ) {
        for i in 0..parent.child_count() {
            if let Some(child) = parent.child(i as u32) {
                if scope_kinds.contains(&child.kind()) {
                    let name = Self::extract_node_name(&child, text);
                    if !name.is_empty() {
                        let start = child.start_position();
                        out.push(BreadcrumbSymbol {
                            name,
                            kind: child.kind().to_string(),
                            line: start.row,
                            col: start.column,
                        });
                    }
                } else {
                    // Recurse into non-scope nodes (e.g. `impl_item` body block)
                    // to find nested scope children
                    Self::collect_child_scopes(&child, text, scope_kinds, out);
                }
            }
        }
    }
}

/// A symbol in the breadcrumb hierarchy (e.g. a function, struct, class).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BreadcrumbSymbol {
    pub name: String,
    pub kind: String,
    /// Start line (0-indexed) of the scope-defining node.
    pub line: usize,
    /// Start column (0-indexed) of the scope-defining node.
    pub col: usize,
}

// Plain, owned types for the native plugin API — never a tree-sitter
// `Node`/`Tree` itself, which borrows from the parse tree. `row`/`end_row`
// are 0-indexed source lines; `col`/`end_col` are 0-indexed **byte** offsets
// within that line (tree-sitter's native `Point` column unit).

/// A byte-column range in source text, tree-sitter's native unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyntaxRangeInfo {
    pub start_row: usize,
    pub start_col: usize,
    pub end_row: usize,
    pub end_col: usize,
}

impl SyntaxRangeInfo {
    fn from_node(node: &tree_sitter::Node) -> Self {
        let start = node.start_position();
        let end = node.end_position();
        Self {
            start_row: start.row,
            start_col: start.column,
            end_row: end.row,
            end_col: end.column,
        }
    }
}

/// A node's immediate parent, as reported by [`SyntaxNodeInfo`]'s
/// `parent` field — just the parent's own `kind`/range, not its own parent
/// (no unbounded ancestor chain; a plugin wanting more walks up itself via
/// repeated `node_at` calls at the parent's own start position).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxNodeSummary {
    pub kind: String,
    pub range: SyntaxRangeInfo,
}

/// [`Syntax::node_at`]'s return value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxNodeInfo {
    pub kind: String,
    pub range: SyntaxRangeInfo,
    pub language: String,
    pub parent: Option<SyntaxNodeSummary>,
}

/// One capture from [`Syntax::query_captures`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxCaptureInfo {
    /// The query's `@capture.name` for this node (without the leading `@`).
    pub name: String,
    pub kind: String,
    pub range: SyntaxRangeInfo,
}

impl Syntax {
    /// The smallest tree-sitter node spanning `(row, col)`, plus its immediate
    /// parent. `col` is a 0-indexed byte offset within `row`. Returns an error
    /// when nothing has been parsed yet, the position is out of range, or
    /// [`Self::is_stale`] — the tree's positions aren't trustworthy against
    /// the current text yet; call [`Self::continue_parse`] first.
    pub fn node_at(&self, row: usize, col: usize) -> Result<SyntaxNodeInfo, String> {
        if self.is_stale() {
            return Err("tree is stale pending Syntax::continue_parse".to_string());
        }
        let tree = self
            .tree()
            .ok_or("buffer has not been parsed by tree-sitter yet")?;
        let point = Point::new(row, col);
        let node = tree
            .root_node()
            .descendant_for_point_range(point, point)
            .ok_or("no syntax node at that position")?;
        let parent = node.parent().map(|p| SyntaxNodeSummary {
            kind: p.kind().to_string(),
            range: SyntaxRangeInfo::from_node(&p),
        });
        Ok(SyntaxNodeInfo {
            kind: node.kind().to_string(),
            range: SyntaxRangeInfo::from_node(&node),
            language: self.language_id().to_string(),
            parent,
        })
    }

    /// Compile an ad hoc query against this buffer's language and run it over
    /// the most recent parse tree, optionally restricted to the 0-indexed,
    /// exclusive `[start_row, end_row)` row range. `text` must be the same text
    /// the tree was parsed from.
    pub fn query_captures(
        &self,
        text: &str,
        query_source: &str,
        range: Option<(usize, usize)>,
    ) -> Result<Vec<SyntaxCaptureInfo>, String> {
        let tree = self
            .tree()
            .ok_or("buffer has not been parsed by tree-sitter yet")?;
        let query = Query::new(&self.ts_language(), query_source)
            .map_err(|e| format!("invalid query: {e}"))?;
        let mut cursor = QueryCursor::new();
        if let Some((start_row, end_row)) = range {
            // Exclusive `end_row`, the usual `[start, end)` row range:
            // `(end_row, 0)` as the upper bound includes every match
            // starting on a row `< end_row` and excludes row `end_row`
            // itself.
            cursor.set_point_range(Point::new(start_row, 0)..Point::new(end_row, 0));
        }
        let mut matches = cursor.matches(&query, tree.root_node(), text.as_bytes());
        let mut out = Vec::new();
        while let Some(m) = matches.next() {
            for capture in m.captures {
                let name = query.capture_names()[capture.index as usize].to_string();
                out.push(SyntaxCaptureInfo {
                    name,
                    kind: capture.node.kind().to_string(),
                    range: SyntaxRangeInfo::from_node(&capture.node),
                });
            }
        }
        Ok(out)
    }
}

/// The inverse of `edit`: turns an [`InputEdit`] describing `text A ->
/// text B` into one describing `text B -> text A`, by swapping
/// `old_end_byte`/`new_end_byte` and their matching [`Point`]s —
/// `start_byte`/`start_position` are shared by both directions, since
/// neither edit touches the text before them.
///
/// [`Syntax::reparse_with_edits_from_chunks`] is how an undo step replays
/// a group's own recorded forward edits backwards against the tree: each
/// one run through this, taken in the group's *reverse* order, puts the
/// tree back exactly where it was before those edits ever landed — no
/// diffing the text to recover what changed.
pub fn invert_edit(edit: InputEdit) -> InputEdit {
    InputEdit {
        start_byte: edit.start_byte,
        old_end_byte: edit.new_end_byte,
        new_end_byte: edit.old_end_byte,
        start_position: edit.start_position,
        old_end_position: edit.new_end_position,
        new_end_position: edit.old_end_position,
    }
}

/// Applies `edit` to `old`, returning the new text and the exact
/// [`InputEdit`] describing the change.
///
/// [`Edit`]'s columns count `char`s within a line; tree-sitter's are bytes.
/// An [`Edit`] variant without an exact conversion here goes through
/// [`VecBuffer`](quadraui_text::VecBuffer) and [`compute_edit`] instead,
/// which is still a correct (if possibly wider) [`InputEdit`].
fn input_edit_for(old: &str, edit: &Edit) -> Result<(InputEdit, String), EditError> {
    let (start_byte, old_end_byte, inserted) = match edit {
        Edit::Insert { pos, text } => {
            let at = byte_for_pos(old, *pos).ok_or(EditError::PosOutOfBounds(*pos))?;
            (at, at, text.as_str())
        }
        Edit::Delete { range } => {
            let start =
                byte_for_pos(old, range.start).ok_or(EditError::RangeOutOfBounds(*range))?;
            let end = byte_for_pos(old, range.end).ok_or(EditError::RangeOutOfBounds(*range))?;
            (start, end, "")
        }
        other => {
            use quadraui_text::TextBuffer;
            let mut buffer = quadraui_text::VecBuffer::from_text(old);
            buffer.apply(other.clone())?;
            let new = buffer.text();
            let input_edit = compute_edit(old, &new).unwrap_or(InputEdit {
                start_byte: 0,
                old_end_byte: 0,
                new_end_byte: 0,
                start_position: Point::new(0, 0),
                old_end_position: Point::new(0, 0),
                new_end_position: Point::new(0, 0),
            });
            return Ok((input_edit, new));
        }
    };
    let mut new = String::with_capacity(old.len() - (old_end_byte - start_byte) + inserted.len());
    new.push_str(&old[..start_byte]);
    new.push_str(inserted);
    new.push_str(&old[old_end_byte..]);
    let new_end_byte = start_byte + inserted.len();
    let input_edit = InputEdit {
        start_byte,
        old_end_byte,
        new_end_byte,
        start_position: point_for_byte(old, start_byte),
        old_end_position: point_for_byte(old, old_end_byte),
        new_end_position: point_for_byte(&new, new_end_byte),
    };
    Ok((input_edit, new))
}

/// Byte offset of `pos` in `text`, or `None` if `pos.line` is past the last
/// line or `pos.col` past the end of its line. A column equal to the line's
/// `char` count (end of line) is valid.
fn byte_for_pos(text: &str, pos: Pos) -> Option<usize> {
    let mut line_start = 0;
    for _ in 0..pos.line {
        line_start += text[line_start..].find('\n')? + 1;
    }
    let line_end = text[line_start..]
        .find('\n')
        .map_or(text.len(), |i| line_start + i);
    let line = &text[line_start..line_end];
    let mut chars = line.char_indices().map(|(i, _)| i).chain(Some(line.len()));
    chars.nth(pos.col).map(|i| line_start + i)
}

/// The tree-sitter [`Point`] at the end of `line` in `text` — its byte
/// length, the column just past its last character and before any
/// newline. [`Syntax::fold_range_at`] anchors its tree lookup here rather
/// than at column 0; see that method's own doc for why. `None` if `line`
/// is past `text`'s last line, same contract as [`byte_for_pos`].
/// A detached handle on a [`Syntax`]'s parse tree that answers
/// [`Syntax::fold_range_at`]'s query without borrowing the `Syntax`
/// itself, built by [`Syntax::fold_tree`].
#[derive(Debug, Clone)]
pub struct FoldTree {
    tree: Tree,
    language: SyntaxLanguage,
}

impl FoldTree {
    /// The foldable range headed by `line`, like
    /// [`Syntax::fold_range_at`]. `line_len` is `line`'s length in bytes
    /// (without its line break): the column the descent starts from,
    /// which [`Syntax::fold_range_at`] reads off its own copy of the text.
    pub fn fold_range_at(&self, line: usize, line_len: usize) -> Option<(usize, usize)> {
        fold_range_in_tree(&self.tree, self.language, line, Point::new(line, line_len))
    }
}

/// [`Syntax::fold_range_at`]'s descent: from the smallest node enclosing
/// `point` (the end of `line`), the innermost foldable ancestor starting
/// on `line` that spans at least one more line.
fn fold_range_in_tree(
    tree: &Tree,
    language: SyntaxLanguage,
    line: usize,
    point: Point,
) -> Option<(usize, usize)> {
    let fold_kinds = language.fold_node_kinds();
    if fold_kinds.is_empty() {
        return None;
    }
    let mut cur = tree.root_node().descendant_for_point_range(point, point);
    while let Some(n) = cur {
        let start = n.start_position();
        if start.row == line {
            if let Some((_, exclude_last_row)) =
                fold_kinds.iter().find(|(kind, _)| *kind == n.kind())
            {
                let end = n.end_position();
                // tree-sitter's own convention: an end position at
                // column 0 means the node's content stops at the end
                // of the *previous* row — that row, not `end.row`
                // itself, is the node's true last content line (e.g.
                // a markdown `section` that ends exactly where the
                // next sibling heading begins).
                let content_end_row = if end.column == 0 && end.row > 0 {
                    end.row - 1
                } else {
                    end.row
                };
                let fold_end = if *exclude_last_row {
                    content_end_row.wrapping_sub(1)
                } else {
                    content_end_row
                };
                if fold_end > start.row && fold_end != usize::MAX {
                    return Some((start.row, fold_end));
                }
            }
        }
        cur = n.parent();
    }
    None
}

/// [`Syntax::indent_depths`]'s own per-line depth: the count of enclosing
/// [`language::SyntaxLanguage::indent_node_kinds`] containers that open
/// strictly before `line`, except the one (if any) whose own span ends
/// exactly where the leaf at `line`'s first non-blank column does — that
/// container is the one this line itself closes, so it contributes the
/// closing line's indent unchanged rather than one level deeper. `None`
/// when `line` is blank (nothing to report; [`Syntax::indent_depths`]'s
/// own caller never re-indents a blank line anyway) or sits inside a
/// multi-line string/comment/fenced-code-block that started on an
/// earlier line, which a re-indenter must leave alone.
fn indent_depth_at_line(tree: &Tree, kinds: &[&str], text: &str, line: usize) -> Option<usize> {
    let point = line_first_non_blank_point(text, line)?;
    let leaf = tree.root_node().descendant_for_point_range(point, point)?;
    if is_opaque_ancestor(leaf, line) {
        return None;
    }
    let mut depth = 0usize;
    let mut cur = leaf;
    while let Some(parent) = cur.parent() {
        if parent.start_position().row < line
            && kinds.contains(&parent.kind())
            && cur.end_byte() != parent.end_byte()
        {
            depth += 1;
        }
        cur = parent;
    }
    Some(depth)
}

/// Whether `leaf` (the node at some line's first non-blank column) sits
/// inside a string/comment/fenced-code-block/heredoc ancestor that started
/// before `line` — multi-line opaque content a re-indenter must never
/// reflow the inside of. Matched by kind substring rather than an exact
/// list per grammar (`string_literal`, `raw_string_literal`,
/// `line_comment`, `block_comment`, `comment`, `heredoc_body`,
/// `heredoc_content`, …) since every grammar this crate supports already
/// names its own opaque-content nodes with one of these words.
fn is_opaque_ancestor(leaf: tree_sitter::Node, line: usize) -> bool {
    let mut probe = Some(leaf);
    while let Some(n) = probe {
        if n.start_position().row < line {
            let kind = n.kind();
            if kind.contains("string")
                || kind.contains("comment")
                || kind.contains("code_block")
                || kind.contains("heredoc")
            {
                return true;
            }
        }
        probe = n.parent();
    }
    false
}

/// The byte offset where `line` begins — `None` when `line` is past the
/// end of `text` (fewer than `line` newlines in it). Shared by
/// [`line_first_non_blank_point`], [`line_start_point`] and
/// [`line_end_point`], which each only need a different offset *within*
/// that line.
fn line_byte_start(text: &str, line: usize) -> Option<usize> {
    let mut line_start = 0;
    for _ in 0..line {
        line_start += text[line_start..].find('\n')? + 1;
    }
    Some(line_start)
}

/// The [`Point`] of `line`'s first non-whitespace character, or `None`
/// for a line that is blank (or past the end of `text`).
fn line_first_non_blank_point(text: &str, line: usize) -> Option<Point> {
    let line_start = line_byte_start(text, line)?;
    let rest = &text[line_start..];
    let line_text = &rest[..rest.find('\n').unwrap_or(rest.len())];
    let offset = line_text.find(|c: char| !c.is_whitespace())?;
    Some(Point::new(line, offset))
}

/// The [`Point`] at the very start of `line` — `None` when `line` is past
/// the end of `text`, the same bound [`line_end_point`] checks.
fn line_start_point(text: &str, line: usize) -> Option<Point> {
    line_byte_start(text, line)?;
    Some(Point::new(line, 0))
}

fn line_end_point(text: &str, line: usize) -> Option<Point> {
    let line_start = line_byte_start(text, line)?;
    let line_end = text[line_start..]
        .find('\n')
        .map_or(text.len(), |i| line_start + i);
    Some(Point::new(line, line_end - line_start))
}

/// Compute the single [`InputEdit`] describing how `old` text became `new`
/// text, via longest common prefix/suffix — the technique editors without
/// an exact edit-event log use to recover an edit descriptor tree-sitter
/// can incrementally reparse against. When several disjoint edits
/// (e.g. multi-cursor inserts) happened between calls, this collapses them
/// into one bounding region spanning the first to the last difference —
/// still a *correct* edit descriptor (it accurately describes what the old
/// and new text are either side of, and inside, that region), just one
/// tree-sitter can reuse fewer subtrees within. Returns `None` if the two
/// texts are identical.
fn compute_edit(old: &str, new: &str) -> Option<InputEdit> {
    if old == new {
        return None;
    }
    let old_b = old.as_bytes();
    let new_b = new.as_bytes();

    let common_prefix = old_b
        .iter()
        .zip(new_b.iter())
        .take_while(|(a, b)| a == b)
        .count();

    // Suffix match must not eat back into the already-matched prefix.
    let max_suffix = old_b.len().min(new_b.len()) - common_prefix;
    let common_suffix = old_b[common_prefix..]
        .iter()
        .rev()
        .zip(new_b[common_prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count()
        .min(max_suffix);

    let mut start_byte = common_prefix;
    let mut old_end_byte = old_b.len() - common_suffix;
    let mut new_end_byte = new_b.len() - common_suffix;

    // `common_prefix`/`common_suffix` are a raw byte-level longest-common
    // prefix/suffix scan with no UTF-8 awareness, so the boundaries they
    // produce can land in the middle of a multi-byte codepoint whenever
    // the old and new text share a *partial* encoding of two distinct
    // characters at the same position — e.g. replacing `字` (U+5B57,
    // `E5 AD 97`) with `存` (U+5B58, `E5 AD 98`): the two encodings share
    // their first two bytes, so the prefix scan stops one byte short of
    // the full character. Every consumer of this `InputEdit` (this
    // module's own `&str` slicing, plus any host that slices its own text
    // by the reported offsets) indexes `&str` by these offsets, which panics
    // on a non-char-boundary index. So all three offsets get snapped to a
    // real char boundary before returning.
    //
    // **Snap direction is load-bearing: outwards, never inwards.** Each
    // offset moves in whichever direction *grows* the reported edit — the
    // start back towards byte 0, both ends forwards towards the end of
    // their own text. Growing an edit is always safe (it just asks
    // tree-sitter to reuse fewer subtrees than it strictly could); but
    // *shrinking* one is a correctness bug, because the region excluded
    // from the edit is a region we have told tree-sitter is unchanged
    // when in fact it may not be. Snapping the ends inwards would produce
    // a zero-width no-op `InputEdit` for `old = "字"` (`E5 AD 97`) /
    // `new = "җ"` (`D2 97`) — a complete character replacement reported
    // to tree-sitter as "nothing changed", leaving a stale subtree over
    // entirely different text (garbled highlighting).
    //
    // Snapping outwards is also what makes the three offsets *mutually*
    // consistent without any cross-derivation:
    //
    // * `start_byte` starts at `common_prefix`, inside the shared prefix,
    //   where `old_b` and `new_b` agree byte-for-byte. Walking it
    //   backwards stays inside that shared region, so the boundary it
    //   finds is the same boundary in both texts. (It is still checked
    //   against both, cheaply, rather than resting on that argument.)
    // * `old_end_byte`/`new_end_byte` both start at the first byte of the
    //   shared *suffix* in their respective texts, and that suffix is
    //   byte-identical between them. Walking each forwards therefore
    //   skips the same number of leading continuation bytes of the same
    //   identical byte sequence, i.e. both advance by the same amount and
    //   the bytes beyond them stay equal — the "old and new agree after
    //   the edit" invariant `InputEdit` means is preserved. Each is
    //   nonetheless snapped against *its own* text independently, because
    //   that is the property that actually has to hold for `&str`
    //   indexing, and because transferring a delta computed in one text
    //   to the other is precisely the asymmetry that broke here before:
    //   an *inward* walk leaves the shared suffix almost immediately and
    //   continues into the genuinely-differing middle region, where a
    //   delta measured in `old_b` means nothing in `new_b`.
    while start_byte > 0
        && (!is_utf8_char_boundary(old_b, start_byte) || !is_utf8_char_boundary(new_b, start_byte))
    {
        start_byte -= 1;
    }
    while old_end_byte < old_b.len() && !is_utf8_char_boundary(old_b, old_end_byte) {
        old_end_byte += 1;
    }
    while new_end_byte < new_b.len() && !is_utf8_char_boundary(new_b, new_end_byte) {
        new_end_byte += 1;
    }

    // Outward snapping only ever moves `start_byte` down and the two ends
    // up, and `start_byte <= min(old_end_byte, new_end_byte)` held before
    // it (`common_suffix` is capped at `max_suffix` precisely so the
    // suffix can't eat back into the prefix), so the `InputEdit`'s own
    // ordering invariant holds by construction.
    debug_assert!(start_byte <= old_end_byte && start_byte <= new_end_byte);

    Some(InputEdit {
        start_byte,
        old_end_byte,
        new_end_byte,
        start_position: point_for_byte(old, start_byte),
        old_end_position: point_for_byte(old, old_end_byte),
        new_end_position: point_for_byte(new, new_end_byte),
    })
}

/// Whether `bytes[i]` starts a UTF-8 character (or `i` is past the end) —
/// a local, single-byte check equivalent to `str::is_char_boundary`, usable
/// on a raw `&[u8]` slice that isn't (yet) known to be a boundary-aligned
/// `&str`. See [`compute_edit`] for why this matters.
fn is_utf8_char_boundary(bytes: &[u8], i: usize) -> bool {
    i >= bytes.len() || (bytes[i] & 0xC0) != 0x80
}

/// Row/column (tree-sitter's `Point`, byte-based column) of `byte_offset`
/// within `text`, used to build [`InputEdit`] positions.
fn point_for_byte(text: &str, byte_offset: usize) -> Point {
    let bytes = &text.as_bytes()[..byte_offset];
    let row = bytes.iter().filter(|&&b| b == b'\n').count();
    let column = match bytes.iter().rposition(|&b| b == b'\n') {
        Some(newline_idx) => byte_offset - newline_idx - 1,
        None => byte_offset,
    };
    Point::new(row, column)
}

// The tests below exercise many grammars side by side, so they only build
// with every grammar enabled (the default).
#[cfg(all(test, feature = "all-languages"))]
mod tests {
    use super::*;

    #[test]
    fn test_language_detection_rust() {
        assert_eq!(
            SyntaxLanguage::from_path("main.rs"),
            Some(SyntaxLanguage::Rust)
        );
        assert_eq!(
            SyntaxLanguage::from_path("/path/to/file.RS"),
            Some(SyntaxLanguage::Rust)
        );
    }

    #[test]
    fn test_language_detection_python() {
        assert_eq!(
            SyntaxLanguage::from_path("script.py"),
            Some(SyntaxLanguage::Python)
        );
        assert_eq!(
            SyntaxLanguage::from_path("app.pyw"),
            Some(SyntaxLanguage::Python)
        );
        assert_eq!(
            SyntaxLanguage::from_path("/path/to/file.PY"),
            Some(SyntaxLanguage::Python)
        );
    }

    #[test]
    fn test_language_detection_javascript() {
        assert_eq!(
            SyntaxLanguage::from_path("app.js"),
            Some(SyntaxLanguage::JavaScript)
        );
        assert_eq!(
            SyntaxLanguage::from_path("component.jsx"),
            Some(SyntaxLanguage::JavaScript)
        );
        assert_eq!(
            SyntaxLanguage::from_path("module.mjs"),
            Some(SyntaxLanguage::JavaScript)
        );
        assert_eq!(
            SyntaxLanguage::from_path("common.cjs"),
            Some(SyntaxLanguage::JavaScript)
        );
    }

    #[test]
    fn test_language_detection_go() {
        assert_eq!(
            SyntaxLanguage::from_path("main.go"),
            Some(SyntaxLanguage::Go)
        );
        assert_eq!(
            SyntaxLanguage::from_path("/path/to/file.GO"),
            Some(SyntaxLanguage::Go)
        );
    }

    #[test]
    fn test_language_detection_cpp() {
        assert_eq!(
            SyntaxLanguage::from_path("main.cpp"),
            Some(SyntaxLanguage::Cpp)
        );
        assert_eq!(
            SyntaxLanguage::from_path("file.cc"),
            Some(SyntaxLanguage::Cpp)
        );
        assert_eq!(
            SyntaxLanguage::from_path("file.cxx"),
            Some(SyntaxLanguage::Cpp)
        );
        assert_eq!(
            SyntaxLanguage::from_path("file.c++"),
            Some(SyntaxLanguage::Cpp)
        );
        assert_eq!(
            SyntaxLanguage::from_path("header.hpp"),
            Some(SyntaxLanguage::Cpp)
        );
        assert_eq!(
            SyntaxLanguage::from_path("header.hh"),
            Some(SyntaxLanguage::Cpp)
        );
        assert_eq!(
            SyntaxLanguage::from_path("header.hxx"),
            Some(SyntaxLanguage::Cpp)
        );
    }

    #[test]
    fn test_language_detection_c() {
        assert_eq!(SyntaxLanguage::from_path("main.c"), Some(SyntaxLanguage::C));
        assert_eq!(
            SyntaxLanguage::from_path("header.h"),
            Some(SyntaxLanguage::C)
        );
        assert_eq!(
            SyntaxLanguage::from_path("/path/to/FILE.C"),
            Some(SyntaxLanguage::C)
        );
    }

    #[test]
    fn test_language_detection_typescript() {
        assert_eq!(
            SyntaxLanguage::from_path("app.ts"),
            Some(SyntaxLanguage::TypeScript)
        );
        assert_eq!(
            SyntaxLanguage::from_path("component.tsx"),
            Some(SyntaxLanguage::TypeScriptReact)
        );
        assert_eq!(
            SyntaxLanguage::from_path("/path/to/file.TS"),
            Some(SyntaxLanguage::TypeScript)
        );
    }

    #[test]
    fn test_language_detection_html() {
        assert_eq!(
            SyntaxLanguage::from_path("index.html"),
            Some(SyntaxLanguage::Html)
        );
        assert_eq!(
            SyntaxLanguage::from_path("page.htm"),
            Some(SyntaxLanguage::Html)
        );
    }

    #[test]
    fn test_language_detection_yaml() {
        assert_eq!(
            SyntaxLanguage::from_path("config.yaml"),
            Some(SyntaxLanguage::Yaml)
        );
        assert_eq!(
            SyntaxLanguage::from_path("config.yml"),
            Some(SyntaxLanguage::Yaml)
        );
        assert_eq!(
            SyntaxLanguage::from_path("CONFIG.YAML"),
            Some(SyntaxLanguage::Yaml)
        );
    }

    #[test]
    fn test_language_detection_latex() {
        assert_eq!(
            SyntaxLanguage::from_path("paper.tex"),
            Some(SyntaxLanguage::Latex)
        );
        assert_eq!(
            SyntaxLanguage::from_path("refs.bib"),
            Some(SyntaxLanguage::Latex)
        );
        assert_eq!(
            SyntaxLanguage::from_path("custom.cls"),
            Some(SyntaxLanguage::Latex)
        );
        assert_eq!(
            SyntaxLanguage::from_path("package.sty"),
            Some(SyntaxLanguage::Latex)
        );
        assert_eq!(
            SyntaxLanguage::from_path("doc.dtx"),
            Some(SyntaxLanguage::Latex)
        );
        assert_eq!(
            SyntaxLanguage::from_path("main.ltx"),
            Some(SyntaxLanguage::Latex)
        );
        assert_eq!(
            SyntaxLanguage::from_path("PAPER.TEX"),
            Some(SyntaxLanguage::Latex)
        );
    }

    #[test]
    fn test_language_detection_lua() {
        assert_eq!(
            SyntaxLanguage::from_path("init.lua"),
            Some(SyntaxLanguage::Lua)
        );
    }

    #[test]
    fn test_language_detection_markdown() {
        assert_eq!(
            SyntaxLanguage::from_path("README.md"),
            Some(SyntaxLanguage::Markdown)
        );
        assert_eq!(
            SyntaxLanguage::from_path("notes.markdown"),
            Some(SyntaxLanguage::Markdown)
        );
        assert_eq!(
            SyntaxLanguage::from_path("page.mdx"),
            Some(SyntaxLanguage::Markdown)
        );
    }

    #[test]
    fn test_lua_parse_basic() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Lua);
        let highlights = syntax.parse("function hello()\n  local x = 42\nend\n");
        assert!(!highlights.is_empty());
        // Should have keyword and function captures
        assert!(highlights.iter().any(|(_, _, s)| s == "keyword"));
        assert!(highlights.iter().any(|(_, _, s)| s == "function"));
    }

    #[test]
    fn test_markdown_parse_basic() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Markdown);
        let highlights = syntax.parse("# Hello World\n\nSome text.\n\n```rust\nlet x = 1;\n```\n");
        assert!(!highlights.is_empty());
        // Should have heading (function) captures
        assert!(highlights.iter().any(|(_, _, s)| s == "function"));
    }

    #[test]
    fn test_language_detection_css() {
        assert_eq!(
            SyntaxLanguage::from_path("style.css"),
            Some(SyntaxLanguage::Css)
        );
        assert_eq!(
            SyntaxLanguage::from_path("STYLE.CSS"),
            Some(SyntaxLanguage::Css)
        );
    }

    #[test]
    fn test_language_detection_json() {
        assert_eq!(
            SyntaxLanguage::from_path("config.json"),
            Some(SyntaxLanguage::Json)
        );
        assert_eq!(
            SyntaxLanguage::from_path("tsconfig.jsonc"),
            Some(SyntaxLanguage::Json)
        );
    }

    #[test]
    fn test_language_detection_bash() {
        assert_eq!(
            SyntaxLanguage::from_path("build.sh"),
            Some(SyntaxLanguage::Bash)
        );
        assert_eq!(
            SyntaxLanguage::from_path("script.bash"),
            Some(SyntaxLanguage::Bash)
        );
        assert_eq!(
            SyntaxLanguage::from_path("config.zsh"),
            Some(SyntaxLanguage::Bash)
        );
    }

    #[test]
    fn test_language_detection_ruby() {
        assert_eq!(
            SyntaxLanguage::from_path("app.rb"),
            Some(SyntaxLanguage::Ruby)
        );
        assert_eq!(
            SyntaxLanguage::from_path("APP.RB"),
            Some(SyntaxLanguage::Ruby)
        );
    }

    #[test]
    fn test_language_detection_csharp() {
        assert_eq!(
            SyntaxLanguage::from_path("Program.cs"),
            Some(SyntaxLanguage::CSharp)
        );
        assert_eq!(
            SyntaxLanguage::from_path("PROGRAM.CS"),
            Some(SyntaxLanguage::CSharp)
        );
    }

    #[test]
    fn test_language_detection_java() {
        assert_eq!(
            SyntaxLanguage::from_path("Main.java"),
            Some(SyntaxLanguage::Java)
        );
        assert_eq!(
            SyntaxLanguage::from_path("MAIN.JAVA"),
            Some(SyntaxLanguage::Java)
        );
    }

    #[test]
    fn test_language_detection_toml() {
        assert_eq!(
            SyntaxLanguage::from_path("Cargo.toml"),
            Some(SyntaxLanguage::Toml)
        );
        assert_eq!(
            SyntaxLanguage::from_path("CARGO.TOML"),
            Some(SyntaxLanguage::Toml)
        );
    }

    #[test]
    fn test_language_detection_unknown() {
        assert_eq!(SyntaxLanguage::from_path("file.txt"), None);
        assert_eq!(SyntaxLanguage::from_path("no_extension"), None);
    }

    #[test]
    fn test_from_name() {
        assert_eq!(
            SyntaxLanguage::from_name("rust"),
            Some(SyntaxLanguage::Rust)
        );
        assert_eq!(SyntaxLanguage::from_name("rs"), Some(SyntaxLanguage::Rust));
        assert_eq!(
            SyntaxLanguage::from_name("Rust"),
            Some(SyntaxLanguage::Rust)
        );
        assert_eq!(
            SyntaxLanguage::from_name("python"),
            Some(SyntaxLanguage::Python)
        );
        assert_eq!(
            SyntaxLanguage::from_name("py"),
            Some(SyntaxLanguage::Python)
        );
        assert_eq!(
            SyntaxLanguage::from_name("js"),
            Some(SyntaxLanguage::JavaScript)
        );
        assert_eq!(
            SyntaxLanguage::from_name("typescript"),
            Some(SyntaxLanguage::TypeScript)
        );
        assert_eq!(
            SyntaxLanguage::from_name("tsx"),
            Some(SyntaxLanguage::TypeScriptReact)
        );
        assert_eq!(
            SyntaxLanguage::from_name("golang"),
            Some(SyntaxLanguage::Go)
        );
        assert_eq!(SyntaxLanguage::from_name("c++"), Some(SyntaxLanguage::Cpp));
        assert_eq!(
            SyntaxLanguage::from_name("c#"),
            Some(SyntaxLanguage::CSharp)
        );
        assert_eq!(
            SyntaxLanguage::from_name("shell"),
            Some(SyntaxLanguage::Bash)
        );
        assert_eq!(SyntaxLanguage::from_name("yml"), Some(SyntaxLanguage::Yaml));
        assert_eq!(
            SyntaxLanguage::from_name("tex"),
            Some(SyntaxLanguage::Latex)
        );
        assert_eq!(SyntaxLanguage::from_name("unknown_lang"), None);
        assert_eq!(SyntaxLanguage::from_name(""), None);
    }

    #[test]
    fn test_syntax_rust_basic() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
        let code = "fn main() { let x = 42; }\nstruct Foo { bar: u32 }\nimpl Foo { fn baz(&self) -> bool { true } }";
        let highlights = syntax.parse(code);
        assert!(!highlights.is_empty());
        let kinds: std::collections::HashSet<&str> =
            highlights.iter().map(|(_, _, k)| k.as_str()).collect();
        assert!(kinds.contains("keyword"), "missing keyword");
        assert!(kinds.contains("function"), "missing function");
        assert!(kinds.contains("number"), "missing number");
        assert!(kinds.contains("type"), "missing type");
        assert!(
            kinds.contains("punctuation.bracket"),
            "missing punctuation.bracket"
        );
        assert!(kinds.contains("operator"), "missing operator");
        assert!(kinds.contains("boolean"), "missing boolean");
    }

    #[test]
    fn test_syntax_python_basic() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Python);
        let code = "def hello():\n    print('world')";
        let highlights = syntax.parse(code);
        assert!(!highlights.is_empty());
    }

    #[test]
    fn test_syntax_javascript_basic() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::JavaScript);
        let code = "function hello() { return 'world'; }";
        let highlights = syntax.parse(code);
        assert!(!highlights.is_empty());
    }

    #[test]
    fn test_syntax_go_basic() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Go);
        let code = "package main\nfunc main() {}";
        let highlights = syntax.parse(code);
        assert!(!highlights.is_empty());
    }

    #[test]
    fn test_syntax_cpp_basic() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Cpp);
        let code = "int main() { return 0; }";
        let highlights = syntax.parse(code);
        assert!(!highlights.is_empty());
    }

    #[test]
    fn test_reparse_preserves_captures() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
        let code1 = "fn main() { if true { let x = 42; } }";
        let h1 = syntax.parse(code1);
        let kinds1: std::collections::HashSet<&str> =
            h1.iter().map(|(_, _, k)| k.as_str()).collect();
        assert!(
            kinds1.contains("keyword.control"),
            "initial missing keyword.control"
        );
        assert!(kinds1.contains("keyword"), "initial missing keyword");
        assert!(kinds1.contains("boolean"), "initial missing boolean");

        // Simulate edit and re-parse
        let code2 = "fn main() { if true { let x = 43; } }";
        let h2 = syntax.parse(code2);
        let kinds2: std::collections::HashSet<&str> =
            h2.iter().map(|(_, _, k)| k.as_str()).collect();
        assert!(
            kinds2.contains("keyword.control"),
            "reparse missing keyword.control"
        );
        assert!(kinds2.contains("keyword"), "reparse missing keyword");
        assert!(kinds2.contains("boolean"), "reparse missing boolean");
    }

    #[test]
    fn test_highlights_sorted_by_start_byte() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
        let code = "fn main() { if true { let x = 42; } }\nstruct Foo { bar: u32 }";
        let highlights = syntax.parse(code);
        for pair in highlights.windows(2) {
            assert!(
                pair[0].0 <= pair[1].0,
                "highlights not sorted by start_byte: ({}, {}, {}) before ({}, {}, {})",
                pair[0].0,
                pair[0].1,
                pair[0].2,
                pair[1].0,
                pair[1].1,
                pair[1].2,
            );
        }
    }

    #[test]
    fn test_syntax_c_basic() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::C);
        let code = "int main() { return 0; }";
        let highlights = syntax.parse(code);
        assert!(!highlights.is_empty());
    }

    #[test]
    fn test_syntax_typescript_basic() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::TypeScript);
        let code = "interface Foo { bar: string; }\nconst x: Foo = { bar: 'hello' };";
        let highlights = syntax.parse(code);
        assert!(!highlights.is_empty());
    }

    #[test]
    fn test_syntax_css_basic() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Css);
        let code = "body { color: red; }\n.foo { background: blue; }";
        let highlights = syntax.parse(code);
        assert!(!highlights.is_empty());
    }

    #[test]
    fn test_syntax_json_basic() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Json);
        let code = r#"{"name": "test", "value": 42, "enabled": true}"#;
        let highlights = syntax.parse(code);
        assert!(!highlights.is_empty());
    }

    #[test]
    fn test_syntax_bash_basic() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Bash);
        let code = "#!/bin/bash\n# comment\nif [ -f file ]; then\n  echo hello\nfi";
        let highlights = syntax.parse(code);
        assert!(!highlights.is_empty());
    }

    #[test]
    fn test_syntax_ruby_basic() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Ruby);
        let code = "def hello\n  puts 'world'\nend";
        let highlights = syntax.parse(code);
        assert!(!highlights.is_empty());
    }

    #[test]
    fn test_syntax_csharp_basic() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::CSharp);
        let code = "class Foo { public void Bar() { return; } }";
        let highlights = syntax.parse(code);
        assert!(!highlights.is_empty());
    }

    #[test]
    fn test_syntax_java_basic() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Java);
        let code = "public class Main { public static void main(String[] args) {} }";
        let highlights = syntax.parse(code);
        assert!(!highlights.is_empty());
    }

    #[test]
    fn test_syntax_toml_basic() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Toml);
        let code = "[package]\nname = \"vimcode\"\nversion = \"0.1.0\"";
        let highlights = syntax.parse(code);
        assert!(!highlights.is_empty());
    }

    #[test]
    fn test_syntax_yaml_basic() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Yaml);
        let code = "# comment\napp_name: \"MyApp\"\nversion: 1.0\nenabled: true\n";
        let highlights = syntax.parse(code);
        assert!(!highlights.is_empty());
        let kinds: Vec<&str> = highlights.iter().map(|(_, _, k)| k.as_str()).collect();
        assert!(kinds.contains(&"comment"), "should highlight comments");
        assert!(kinds.contains(&"string"), "should highlight quoted strings");
        assert!(
            kinds.contains(&"property"),
            "should highlight keys as property"
        );
        assert!(kinds.contains(&"number"), "should highlight numbers");
        assert!(kinds.contains(&"boolean"), "should highlight booleans");
        // Keys must not be overridden by string — check that key byte range has type, not string
        let key_highlights: Vec<_> = highlights
            .iter()
            .filter(|(s, e, _)| *s == 10 && *e == 18)
            .collect();
        assert!(
            key_highlights.iter().any(|(_, _, k)| k == "property"),
            "key should be property"
        );
        assert!(
            !key_highlights.iter().any(|(_, _, k)| k == "string"),
            "key should NOT be string"
        );
    }

    #[test]
    fn test_syntax_latex_basic() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Latex);
        let code = "\\documentclass{article}\n\\begin{document}\nHello world.\n% a comment\n$x^2 + y^2$\n\\end{document}\n";
        let highlights = syntax.parse(code);
        assert!(!highlights.is_empty());
        let kinds: Vec<&str> = highlights.iter().map(|(_, _, k)| k.as_str()).collect();
        assert!(kinds.contains(&"comment"), "should highlight comments");
        assert!(kinds.contains(&"keyword"), "should highlight commands");
        assert!(kinds.contains(&"type"), "should highlight math");
    }

    #[test]
    fn test_syntax_html_basic() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Html);
        let code = "<html><body class=\"main\">Hello</body></html>";
        let highlights = syntax.parse(code);
        assert!(!highlights.is_empty());
    }

    #[test]
    fn test_syntax_from_path() {
        let syntax_py = Syntax::new_from_path(Some("test.py"));
        assert!(syntax_py.is_some());
        assert_eq!(syntax_py.unwrap().language(), SyntaxLanguage::Python);

        let syntax_js = Syntax::new_from_path(Some("app.js"));
        assert!(syntax_js.is_some());
        assert_eq!(syntax_js.unwrap().language(), SyntaxLanguage::JavaScript);

        let syntax_ts = Syntax::new_from_path(Some("app.ts"));
        assert!(syntax_ts.is_some());
        assert_eq!(syntax_ts.unwrap().language(), SyntaxLanguage::TypeScript);

        let syntax_unknown = Syntax::new_from_path(Some("file.txt"));
        assert!(syntax_unknown.is_none());
    }

    #[test]
    fn test_enclosing_scopes_rust_fn() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
        let code = "fn hello() {\n    let x = 1;\n}\n";
        syntax.parse(code);
        let scopes = syntax.enclosing_scopes(code, 1, 8);
        assert_eq!(scopes.len(), 1);
        assert_eq!(scopes[0].name, "hello");
        assert_eq!(scopes[0].kind, "function_item");
    }

    #[test]
    fn test_enclosing_scopes_empty_without_parse() {
        let syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
        let scopes = syntax.enclosing_scopes("fn main() {}", 0, 5);
        assert!(scopes.is_empty());
    }

    #[test]
    fn test_enclosing_scopes_go() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Go);
        let code = "package main\nfunc hello() {\n\tx := 1\n}\n";
        syntax.parse(code);
        let scopes = syntax.enclosing_scopes(code, 2, 1);
        assert_eq!(scopes.len(), 1);
        assert_eq!(scopes[0].name, "hello");
    }

    #[test]
    fn test_language_id_round_trip() {
        // Every variant should round-trip through language_id → from_language_id
        let langs = [
            SyntaxLanguage::Rust,
            SyntaxLanguage::Python,
            SyntaxLanguage::JavaScript,
            SyntaxLanguage::TypeScript,
            SyntaxLanguage::Go,
            SyntaxLanguage::C,
            SyntaxLanguage::Cpp,
            SyntaxLanguage::CSharp,
            SyntaxLanguage::Java,
            SyntaxLanguage::Ruby,
            SyntaxLanguage::Lua,
            SyntaxLanguage::Bash,
            SyntaxLanguage::Json,
            SyntaxLanguage::Toml,
            SyntaxLanguage::Yaml,
            SyntaxLanguage::Html,
            SyntaxLanguage::Css,
            SyntaxLanguage::Markdown,
            SyntaxLanguage::Latex,
        ];
        for lang in &langs {
            let id = lang.language_id();
            let back = SyntaxLanguage::from_language_id(id);
            assert_eq!(
                back,
                Some(*lang),
                "round-trip failed for {:?} (id={id})",
                lang
            );
        }
    }

    #[test]
    fn test_override_query_used() {
        // A valid override query should be used instead of the built-in
        let override_q = "(line_comment) @comment";
        let mut syntax =
            Syntax::new_for_language_with_query(SyntaxLanguage::Rust, Some(override_q));
        let highlights = syntax.parse("// hello\nfn main() {}");
        let kinds: std::collections::HashSet<&str> =
            highlights.iter().map(|(_, _, k)| k.as_str()).collect();
        // Should have comment from override but NOT keyword (override doesn't capture keywords)
        assert!(
            kinds.contains("comment"),
            "override should capture comments"
        );
        assert!(
            !kinds.contains("keyword"),
            "override should NOT capture keywords"
        );
    }

    #[test]
    fn test_malformed_override_falls_back() {
        // A malformed override should fall back to the built-in query
        let bad_query = "THIS IS NOT A VALID QUERY !!!";
        let mut syntax = Syntax::new_for_language_with_query(SyntaxLanguage::Rust, Some(bad_query));
        let highlights = syntax.parse("fn main() { let x = 42; }");
        let kinds: std::collections::HashSet<&str> =
            highlights.iter().map(|(_, _, k)| k.as_str()).collect();
        // Should fall back to built-in and have keywords
        assert!(
            kinds.contains("keyword"),
            "fallback should capture keywords"
        );
    }

    #[test]
    fn test_override_map_lookup() {
        let mut overrides = std::collections::HashMap::new();
        overrides.insert("rust".to_string(), "(line_comment) @comment".to_string());
        let mut syntax =
            Syntax::new_from_path_with_overrides(Some("test.rs"), Some(&overrides)).unwrap();
        let highlights = syntax.parse("// hello\nfn main() {}");
        let kinds: std::collections::HashSet<&str> =
            highlights.iter().map(|(_, _, k)| k.as_str()).collect();
        assert!(kinds.contains("comment"));
        assert!(!kinds.contains("keyword"));
    }

    #[test]
    fn test_compute_edit_none_when_unchanged() {
        assert_eq!(compute_edit("same text", "same text"), None);
    }

    #[test]
    fn test_compute_edit_pure_insert() {
        let old = "fn main() {}";
        let new = "fn main() { x }";
        let edit = compute_edit(old, new).expect("texts differ");
        assert_eq!(edit.start_byte, 11);
        assert_eq!(edit.old_end_byte, 11);
        assert_eq!(edit.new_end_byte, 14);
        assert_eq!(&new[edit.start_byte..edit.new_end_byte], " x ");
    }

    #[test]
    fn test_compute_edit_pure_delete() {
        let old = "fn main() { x }";
        let new = "fn main() {}";
        let edit = compute_edit(old, new).expect("texts differ");
        assert_eq!(edit.start_byte, 11);
        assert_eq!(edit.old_end_byte, 14);
        assert_eq!(edit.new_end_byte, 11);
        assert_eq!(&old[edit.start_byte..edit.old_end_byte], " x ");
    }

    #[test]
    fn test_compute_edit_replace_with_newline() {
        let old = "line one\nline two\nline three";
        let new = "line one\nline TWO\nline three";
        let edit = compute_edit(old, new).expect("texts differ");
        assert_eq!(&old[edit.start_byte..edit.old_end_byte], "two");
        assert_eq!(&new[edit.start_byte..edit.new_end_byte], "TWO");
        // The replaced text is on row 1 (0-indexed), after "line one\nline ".
        assert_eq!(edit.start_position.row, 1);
        assert_eq!(edit.start_position.column, "line ".len());
    }

    #[test]
    fn test_compute_edit_shared_prefix_byte_cjk_substitution() {
        // '字' (U+5B57) -> `E5 AD 97`, '存' (U+5B58) -> `E5 AD 98`: they
        // share their first two bytes, so a raw byte-level common-prefix
        // scan between the two strings stops 2 bytes into the 3-byte
        // sequence. Before the char-boundary snap, this
        // made `start_byte`/`new_end_byte` land mid-codepoint, and any
        // `&str` slicing on those offsets (e.g.
        // `update_max_col_incremental`) panicked with "byte index N is
        // not a char boundary". This must not panic, and the edit must
        // still round-trip to the correct before/after substrings on
        // valid char boundaries.
        let old = "let x = \"字\";";
        let new = "let x = \"存\";";
        let edit = compute_edit(old, new).expect("texts differ");
        assert!(old.is_char_boundary(edit.start_byte));
        assert!(old.is_char_boundary(edit.old_end_byte));
        assert!(new.is_char_boundary(edit.start_byte));
        assert!(new.is_char_boundary(edit.new_end_byte));
        assert_eq!(&old[edit.start_byte..edit.old_end_byte], "字");
        assert_eq!(&new[edit.start_byte..edit.new_end_byte], "存");
    }

    #[test]
    fn test_compute_edit_shared_suffix_byte_differing_lengths() {
        // 'җ' (U+0497) is `D2 97` (2 bytes) and '字' (U+5B57) is `E5 AD 97`
        // (3 bytes) — they share their *trailing* byte (`0x97`). Replacing one
        // with the other at the end of the text makes the byte-level
        // common-*suffix* scan match 1 byte, landing both end offsets
        // mid-codepoint. This tests that both directions handle the boundary
        // correctly.
        for (old, new, old_ch, new_ch) in [("җ", "字", 'җ', '字'), ("字", "җ", '字', 'җ')] {
            let edit = compute_edit(old, new).expect("texts differ");
            // Every offset is a real char boundary in *both* texts it is
            // used to index (this is what `&str` range-indexing needs).
            assert!(
                old.is_char_boundary(edit.start_byte),
                "{old:?}->{new:?}: start_byte {} not an old boundary",
                edit.start_byte
            );
            assert!(
                new.is_char_boundary(edit.start_byte),
                "{old:?}->{new:?}: start_byte {} not a new boundary",
                edit.start_byte
            );
            assert!(
                old.is_char_boundary(edit.old_end_byte),
                "{old:?}->{new:?}: old_end_byte {} not an old boundary",
                edit.old_end_byte
            );
            assert!(
                new.is_char_boundary(edit.new_end_byte),
                "{old:?}->{new:?}: new_end_byte {} not a new boundary",
                edit.new_end_byte
            );
            // And the edit actually describes the replacement, rather
            // than collapsing to a no-op that would leave tree-sitter
            // reusing a stale subtree over different text.
            assert_eq!(
                &old[edit.start_byte..edit.old_end_byte],
                old_ch.to_string(),
                "{old:?}->{new:?}: old side of the edit"
            );
            assert_eq!(
                &new[edit.start_byte..edit.new_end_byte],
                new_ch.to_string(),
                "{old:?}->{new:?}: new side of the edit"
            );
            // The untouched tails must still agree — that is the
            // invariant `InputEdit` promises tree-sitter.
            assert_eq!(&old[edit.old_end_byte..], &new[edit.new_end_byte..]);
        }
    }

    #[test]
    fn test_compute_edit_shared_suffix_byte_differing_lengths_mid_text() {
        // Same `җ`/`字` trailing-byte collision, but embedded in code with
        // text on both sides, exercising the non-zero `start_byte` /
        // non-end-of-file path through the same snap.
        for (old, new) in [
            (
                "let a = \"җ\";\nlet b = 1;\n",
                "let a = \"字\";\nlet b = 1;\n",
            ),
            (
                "let a = \"字\";\nlet b = 1;\n",
                "let a = \"җ\";\nlet b = 1;\n",
            ),
        ] {
            let edit = compute_edit(old, new).expect("texts differ");
            assert!(old.is_char_boundary(edit.start_byte));
            assert!(new.is_char_boundary(edit.start_byte));
            assert!(old.is_char_boundary(edit.old_end_byte));
            assert!(new.is_char_boundary(edit.new_end_byte));
            assert_eq!(&old[..edit.start_byte], &new[..edit.start_byte]);
            assert_eq!(&old[edit.old_end_byte..], &new[edit.new_end_byte..]);
            assert_ne!(
                &old[edit.start_byte..edit.old_end_byte],
                &new[edit.start_byte..edit.new_end_byte],
                "a non-empty edit region that is identical on both sides \
                 means the real change was reported as unchanged"
            );
        }
    }

    #[test]
    fn test_compute_edit_multibyte_insert() {
        // common prefix/suffix scanning is byte-based; this just confirms
        // the resulting byte range round-trips to the expected substrings
        // even when the inserted text is multi-byte UTF-8.
        let old = "let s = \"\";";
        let new = "let s = \"héllo 字 🙂\";";
        let edit = compute_edit(old, new).expect("texts differ");
        assert_eq!(&new[edit.start_byte..edit.new_end_byte], "héllo 字 🙂");
        assert_eq!(edit.old_end_byte - edit.start_byte, 0);
    }

    /// A deterministic PCG/LCG-style PRNG — no `rand` dependency, same
    /// sequence on every run.
    struct Lcg(u64);
    impl Lcg {
        fn next_u64(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            self.0
        }
        fn next_usize(&mut self, bound: usize) -> usize {
            if bound == 0 {
                0
            } else {
                (self.next_u64() % bound as u64) as usize
            }
        }
    }

    /// If `c` is one of the deliberately UTF-8-colliding fuzz characters,
    /// the partner it should be substituted for to force the collision.
    fn colliding_partner(c: char, rng: &mut Lcg) -> Option<char> {
        match c {
            // Shares its *leading* two bytes with '存', its *trailing*
            // byte with 'җ' — pick either collision at random.
            '字' => Some(if rng.next_usize(2) == 0 { '存' } else { 'җ' }),
            '存' | 'җ' => Some('字'),
            _ => None,
        }
    }

    /// Apply one random insert or (small) delete to `chars` — operating on
    /// `Vec<char>` rather than raw bytes so every edit lands on a valid
    /// character boundary, including multi-byte UTF-8 (accented Latin,
    /// CJK, emoji) and newlines.
    fn apply_random_edit(chars: &mut Vec<char>, rng: &mut Lcg) {
        // Two deliberately-colliding pairs, because every
        // other char below has a distinct leading *and* trailing byte
        // from every other, which made both classes of bug invisible to
        // the fuzz corpus before they were added:
        //
        // * '字' (U+5B57, `E5 AD 97`) / '存' (U+5B58, `E5 AD 98`) share
        //   their *leading* two bytes, so substituting one for the other
        //   makes the common-*prefix* scan stop one byte short of the
        //   full character.
        // * 'җ' (U+0497, `D2 97`) / '字' (U+5B57, `E5 AD 97`) share their
        //   *trailing* byte and have *different* byte lengths, so
        //   substituting one for the other makes the common-*suffix*
        //   scan stop mid-codepoint, at a different depth into each
        //   text's character.
        //
        // Either lands an `InputEdit` boundary off a char boundary unless
        // `compute_edit` snaps it.
        const CHOICES: &[char] = &[
            'a', 'b', 'c', '_', '(', ')', '{', '}', ';', ' ', '\n', '"', 'é', 'λ', '字', '存', 'җ',
            '🙂',
        ];
        let len = chars.len();
        // In-place substitution is the operation that makes the colliding
        // pairs actually collide — insert or delete shifts everything after it,
        // so the common-prefix/suffix scan meets a differing byte at a
        // character boundary almost every time.
        let roll = rng.next_usize(100);
        if len > 0 && roll < 25 {
            let pos = rng.next_usize(len);
            chars[pos] = colliding_partner(chars[pos], rng)
                .unwrap_or_else(|| CHOICES[rng.next_usize(CHOICES.len())]);
        } else if len == 0 || roll < 70 {
            let pos = rng.next_usize(len + 1);
            let c = CHOICES[rng.next_usize(CHOICES.len())];
            chars.insert(pos, c);
        } else {
            let pos = rng.next_usize(len);
            let max_del = (len - pos).clamp(1, 4);
            let del_len = 1 + rng.next_usize(max_del);
            let end = (pos + del_len).min(len);
            chars.drain(pos..end);
        }
    }

    /// Correctness oracle: a long randomised sequence of inserts
    /// and deletes (multi-byte UTF-8, newlines, random positions) plus
    /// simulated undo/redo (jumping back to an earlier snapshot — from
    /// `Syntax`'s point of view that's just another arbitrary text
    /// transition, the same as any other edit path). After every step,
    /// the incrementally-reparsed tree's highlights must *exactly* match
    /// a fresh full `parse(text, None)` of the same text.
    ///
    /// Removing the `old_tree.edit(&edit);` call (passing an old tree to
    /// `parser.parse` without editing it first) makes this fail within the
    /// first handful of steps, with stale-offset captures.
    #[test]
    fn test_incremental_reparse_matches_full_reparse_fuzz() {
        // The seed contains UTF-8-colliding characters so `colliding_partner`
        // substitutions can fire in the first few steps.
        let seed = "fn main() {\n    let x = 1;\n    let s = \"字存җ\";\n    if x > 0 {\n        println!(\"{}\", x);\n    }\n}\n";
        let mut chars: Vec<char> = seed.chars().collect();
        let mut incremental = Syntax::new_for_language(SyntaxLanguage::Rust);
        // This fuzz loop's own garbled substitutions can trigger tree-sitter
        // error-recovery blowups that have nothing to do with text size — the
        // exact slow case `Syntax::parse_budget` exists to bound — on both
        // the syntax under test and its "fresh full parse" oracle below; the
        // budget itself is covered on its own in
        // `tests/incremental.rs`'s `budget` module, so it's off for both
        // here, to keep this comparison apples-to-apples.
        incremental.set_parse_budget(None);
        incremental.reparse_incremental(&chars.iter().collect::<String>());

        let mut history: Vec<Vec<char>> = vec![chars.clone()];
        let mut rng = Lcg(0xC0FF_EE11_2233_4455);

        for step in 0..400 {
            if step % 17 == 16 && history.len() > 1 {
                // Simulated undo/redo: jump to an earlier snapshot instead
                // of applying a fresh edit.
                let back = 1 + rng.next_usize(history.len() - 1);
                chars = history[history.len() - 1 - back].clone();
            } else {
                apply_random_edit(&mut chars, &mut rng);
            }
            history.push(chars.clone());

            let text: String = chars.iter().collect();
            incremental.reparse_incremental(&text);
            let mut got = incremental.extract_highlights(&text);
            got.sort();

            let mut fresh = Syntax::new_for_language(SyntaxLanguage::Rust);
            fresh.set_parse_budget(None);
            let mut want = fresh.parse(&text);
            want.sort();

            assert_eq!(
                got, want,
                "step {step}: incremental highlights diverged from a fresh full parse\ntext:\n{text:?}"
            );
        }
    }

    /// Deterministic test for the case where a character is substituted for
    /// one of a different byte length that shares its trailing UTF-8 byte
    /// ('җ' = `D2 97` vs '字' = `E5 AD 97`) — highlights must match a fresh
    /// full parse in both directions.
    #[test]
    fn test_incremental_reparse_shared_suffix_byte_substitution_matches_full() {
        for (first, second) in [
            ("let a = \"җ\";\n", "let a = \"字\";\n"),
            ("let a = \"字\";\n", "let a = \"җ\";\n"),
            // Also at the very end of the text, with nothing following to
            // force the suffix scan to stop on a safe ASCII byte.
            ("let a = 1; // җ", "let a = 1; // 字"),
            ("let a = 1; // 字", "let a = 1; // җ"),
        ] {
            let mut incremental = Syntax::new_for_language(SyntaxLanguage::Rust);
            incremental.reparse_incremental(first);
            incremental.reparse_incremental(second);
            let mut got = incremental.extract_highlights(second);
            got.sort();

            let mut fresh = Syntax::new_for_language(SyntaxLanguage::Rust);
            let mut want = fresh.parse(second);
            want.sort();

            assert_eq!(
                got, want,
                "{first:?} -> {second:?}: incremental highlights diverged from a full parse"
            );
        }
    }

    /// After the unavoidable first full parse, typing into a large buffer
    /// must not trigger further full reparses — every subsequent keystroke
    /// should reuse the previous tree via `tree.edit()` and incremental parse.
    #[test]
    fn test_reparse_incremental_no_full_parse_after_first_keystroke() {
        let mut text = "fn main() {\n".to_string();
        for i in 0..2000 {
            text.push_str(&format!("    let v{i} = {i};\n"));
        }
        text.push_str("}\n");

        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
        // This test is about incremental reuse, not about the parse
        // budget (covered on its own in `tests/incremental.rs`'s `budget`
        // module) — a debug build is slow enough that the default budget
        // can cancel even this well-formed 2,000-statement file's very
        // first parse, which would make `full_parses` never increment at
        // all rather than the "additional full reparse" this guards
        // against.
        syntax.set_parse_budget(None);
        syntax.reparse_incremental(&text);
        assert_eq!(syntax.stats().full_parses, 1);

        let insert_at = text.find("let v1000").expect("fixture line present");
        let mut cur = text.clone();
        for (i, ch) in "let_me_type_this_identifier".chars().enumerate() {
            cur.insert(insert_at + i, ch);
            syntax.reparse_incremental(&cur);
        }

        let stats = syntax.stats();
        assert_eq!(
            stats.full_parses,
            1,
            "typing after the first parse triggered {} additional full reparse(s) — \
             every keystroke should reuse the previous tree",
            stats.full_parses - 1
        );
        assert!(
            stats.incremental_parses > 0,
            "expected at least one incremental parse to have run"
        );
    }

    #[test]
    fn visible_line_highlights_matches_whole_file_for_the_lines_it_covers() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
        syntax.reparse("fn a() {\n    let x = 1;\n}\nstruct S { f: u32 }\n");
        let whole = syntax.line_highlights();
        // Lines 1..3: `let x = 1;` and the closing brace.
        let window = syntax.visible_line_highlights(1, 3);
        assert_eq!(window, whole[1..3]);
    }

    #[test]
    fn visible_line_highlights_pads_past_the_last_line() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
        syntax.reparse("fn a() {}\n");
        // The buffer only has 2 lines (the code, then the trailing empty
        // line); asking for a window that runs past it pads with empties
        // instead of panicking or truncating short.
        let window = syntax.visible_line_highlights(1, 5);
        assert_eq!(window.len(), 4);
    }

    #[test]
    fn visible_line_highlights_is_cached_until_the_next_edit() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
        syntax.reparse("fn a() {\n    let x = 1;\n}\n");
        let first = syntax.visible_line_highlights(0, 2);
        assert_eq!(
            syntax.visible_cache.borrow().as_ref().map(|c| c.version),
            Some(syntax.version)
        );
        // Same window, same tree: served from the cache, same result.
        let second = syntax.visible_line_highlights(0, 2);
        assert_eq!(first, second);

        // An edit bumps the version, which must invalidate the cached
        // window's old spans even if a caller asks for that exact same
        // window again afterwards. `fn a` -> `fn ax` shifts every later
        // capture on line 0 by one byte, so the cached window's old spans
        // would be visibly wrong if they survived the edit.
        syntax
            .apply_edit(&Edit::insert(Pos::new(0, 4), "x"))
            .unwrap();
        let cached_version_before = syntax.visible_cache.borrow().as_ref().unwrap().version;
        let after_edit = syntax.visible_line_highlights(0, 2);
        assert_ne!(syntax.version, cached_version_before);
        assert_eq!(
            syntax.visible_cache.borrow().as_ref().map(|c| c.version),
            Some(syntax.version)
        );
        assert_ne!(after_edit, first);
    }

    #[test]
    fn reparse_incremental_owned_avoids_the_extra_string_copy_and_matches_the_borrowing_form() {
        let mut by_ref = Syntax::new_for_language(SyntaxLanguage::Rust);
        by_ref.reparse_incremental("fn a() {}\n");
        by_ref.reparse_incremental("fn ab() {}\n");

        let mut owned = Syntax::new_for_language(SyntaxLanguage::Rust);
        owned.reparse_incremental_owned("fn a() {}\n".to_string());
        owned.reparse_incremental_owned("fn ab() {}\n".to_string());

        assert_eq!(by_ref.text(), owned.text());
        assert_eq!(by_ref.line_highlights(), owned.line_highlights());
    }

    /// A `Syntax` whose parses always run to completion. The default
    /// wall-clock budget can expire on a slow CI runner and leave a parse
    /// pending, which a test asserting on the finished tree can't allow.
    fn unbudgeted(language: SyntaxLanguage) -> Syntax {
        let mut syntax = Syntax::new_for_language(language);
        syntax.set_parse_budget(None);
        syntax
    }

    #[test]
    fn fold_range_at_rust_function_body_hides_the_body_keeps_closing_brace() {
        let mut syntax = unbudgeted(SyntaxLanguage::Rust);
        syntax.reparse("fn main() {\n    let x = 1;\n    let y = 2;\n}\nafter\n");
        assert_eq!(syntax.fold_range_at(0), Some((0, 2)));
        // The closing brace's own line (3) isn't itself a fold header.
        assert_eq!(syntax.fold_range_at(3), None);
    }

    #[test]
    fn fold_range_at_rust_struct_fields_and_block_comment() {
        let mut syntax = unbudgeted(SyntaxLanguage::Rust);
        syntax.reparse(
            "fn main() {\n    let x = 1;\n    /* multi\n    line\n    comment */\n}\n\nstruct Foo {\n    a: u32,\n}\n",
        );
        // The multi-line block comment folds independently of the
        // function body that contains it.
        assert_eq!(syntax.fold_range_at(2), Some((2, 3)));
        // Struct fields fold the same way a function body does.
        assert_eq!(syntax.fold_range_at(7), Some((7, 8)));
    }

    /// A [`FoldTree`] answers the same query as the `Syntax` it was
    /// taken from, given each line's byte length.
    #[test]
    fn fold_tree_matches_fold_range_at_on_every_line() {
        let text = "fn main() {\n    let x = 1;\n    /* multi\n    line\n    comment */\n}\n\nstruct Foo {\n    a: u32,\n}\n";
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
        syntax.reparse(text);
        let tree = syntax.fold_tree().expect("parsed");
        for (line, line_text) in text.lines().enumerate() {
            assert_eq!(
                tree.fold_range_at(line, line_text.len()),
                syntax.fold_range_at(line),
                "line {line}"
            );
        }
        assert!(Syntax::new_for_language(SyntaxLanguage::Rust)
            .fold_tree()
            .is_none());
    }

    #[test]
    fn fold_range_at_rust_single_line_or_empty_block_is_not_foldable() {
        let mut syntax = unbudgeted(SyntaxLanguage::Rust);
        syntax.reparse("fn f() {}\n\nfn g() {\n}\n");
        // A single-line block has no body to hide.
        assert_eq!(syntax.fold_range_at(0), None);
        // Nor does an empty, two-line block — the closing brace sits
        // right under the header with nothing in between.
        assert_eq!(syntax.fold_range_at(2), None);
    }

    #[test]
    fn indent_depths_rust_nested_blocks() {
        let mut syntax = unbudgeted(SyntaxLanguage::Rust);
        let text = "fn outer() {\n    fn inner() {\n        stmt;\n    }\n}\n";
        syntax.reparse(text);
        // Lines: 0 "fn outer() {", 1 "    fn inner() {", 2 "        stmt;",
        // 3 "    }", 4 "}".
        let depths = syntax.indent_depths(0, 4).expect("rust has a table");
        assert_eq!(
            depths,
            vec![Some(0), Some(1), Some(2), Some(1), Some(0)],
            "a nested block's closing brace lands back at its opener's depth"
        );
    }

    #[test]
    fn indent_depths_none_when_the_language_has_no_table() {
        let mut syntax = unbudgeted(SyntaxLanguage::Bash);
        syntax.reparse("echo hi\n");
        assert_eq!(syntax.indent_depths(0, 0), None);
    }

    #[test]
    fn indent_depths_falls_back_on_a_parse_error_in_range() {
        let mut syntax = unbudgeted(SyntaxLanguage::Rust);
        // An unterminated block: tree-sitter marks this subtree erroneous.
        syntax.reparse("fn outer() {\n    let x = (;\n");
        assert_eq!(syntax.indent_depths(0, 1), None);
    }

    #[test]
    fn indent_depths_leaves_a_multiline_string_untouched() {
        let mut syntax = unbudgeted(SyntaxLanguage::Rust);
        let text = "fn f() {\n    let s = \"line one\nline two\";\n}\n";
        syntax.reparse(text);
        let depths = syntax.indent_depths(0, 3).expect("rust has a table");
        // Line 2 is the second half of the string literal that started on
        // line 1 — left alone (`None`) rather than reflowed to depth 1.
        assert_eq!(depths[2], None);
    }

    #[test]
    fn indent_depths_rust_match_arms_stay_one_level_under_the_match() {
        let mut syntax = unbudgeted(SyntaxLanguage::Rust);
        let text = "fn f(x: i32) {\n    match x {\n        0 => \"zero\",\n        _ => \"other\",\n    }\n}\n";
        syntax.reparse(text);
        let depths = syntax.indent_depths(0, 5).expect("rust has a table");
        // Lines: 0 "fn f...{", 1 "    match x {", 2/3 the arms, 4 "    }",
        // 5 "}". A correctly indented `match` must not get flattened back
        // out to the `match` line's own depth.
        assert_eq!(
            depths,
            vec![Some(0), Some(1), Some(2), Some(2), Some(1), Some(0)],
            "match arms indent one level deeper than the match block itself"
        );
    }

    #[test]
    fn indent_depths_rust_struct_literal_fields_stay_nested() {
        let mut syntax = unbudgeted(SyntaxLanguage::Rust);
        let text = "fn f() {\n    let p = Point {\n        x: 1,\n        y: 2,\n    };\n}\n";
        syntax.reparse(text);
        let depths = syntax.indent_depths(0, 5).expect("rust has a table");
        assert_eq!(
            depths,
            vec![Some(0), Some(1), Some(2), Some(2), Some(1), Some(0)],
            "a multi-line struct literal's fields nest under it"
        );
    }

    #[test]
    fn indent_depths_rust_multiline_call_arguments_stay_nested() {
        let mut syntax = unbudgeted(SyntaxLanguage::Rust);
        let text = "fn f() {\n    println!(\n        \"{}\",\n        1\n    );\n}\n";
        syntax.reparse(text);
        let depths = syntax.indent_depths(0, 5).expect("rust has a table");
        assert_eq!(
            depths,
            vec![Some(0), Some(1), Some(2), Some(2), Some(1), Some(0)],
            "a multi-line macro/call's arguments (inside its `token_tree`/\
             `arguments`) nest under the call itself"
        );
    }

    #[test]
    fn indent_depths_c_struct_fields_stay_nested() {
        let mut syntax = unbudgeted(SyntaxLanguage::C);
        let text = "struct Point {\n    int x;\n    int y;\n};\n";
        syntax.reparse(text);
        let depths = syntax.indent_depths(0, 3).expect("c has a table");
        assert_eq!(
            depths,
            vec![Some(0), Some(1), Some(1), Some(0)],
            "a C struct's fields (`field_declaration_list`) nest under it"
        );
    }

    #[test]
    fn indent_depths_javascript_switch_cases_stay_nested() {
        let mut syntax = unbudgeted(SyntaxLanguage::JavaScript);
        let text =
            "function f(x) {\n    switch (x) {\n        case 0:\n            break;\n    }\n}\n";
        syntax.reparse(text);
        let depths = syntax.indent_depths(0, 5).expect("javascript has a table");
        assert_eq!(
            depths,
            vec![Some(0), Some(1), Some(2), Some(2), Some(1), Some(0)],
            "a switch's cases and their own statements (both direct \
             children of `switch_case`, which isn't itself a container) \
             nest one level under the switch (`switch_body`)"
        );
    }

    #[test]
    fn opaque_content_lines_flags_a_python_triple_quoted_strings_continuation() {
        let mut syntax = unbudgeted(SyntaxLanguage::Python);
        let text = "def f():\n    s = \"\"\"line one\n    line two\n    \"\"\"\n    return s\n";
        syntax.reparse(text);
        let opaque = syntax
            .opaque_content_lines(0, 4)
            .expect("python has a tree");
        assert_eq!(
            opaque,
            vec![false, false, true, true, false],
            "only the string's own continuation lines are opaque, not the \
             line it starts on or the `return` after it"
        );
    }

    #[test]
    fn opaque_content_lines_flags_a_markdown_fenced_code_blocks_continuation() {
        let mut syntax = unbudgeted(SyntaxLanguage::Markdown);
        let text = "# Title\n\n```\n  code one\n  code two\n```\n\nafter\n";
        syntax.reparse(text);
        let opaque = syntax
            .opaque_content_lines(0, 7)
            .expect("markdown has a tree");
        assert_eq!(
            opaque,
            vec![false, false, false, true, true, true, false, false],
            "a fenced code block's contents (and its own closing \
             delimiter) are opaque; the heading and the text after the \
             block are not"
        );
    }

    #[test]
    fn opaque_content_lines_flags_a_bash_heredocs_continuation() {
        let mut syntax = unbudgeted(SyntaxLanguage::Bash);
        let text = "cat <<EOF\n  line one\n  line two\nEOF\necho done\n";
        syntax.reparse(text);
        let opaque = syntax.opaque_content_lines(0, 4).expect("bash has a tree");
        assert_eq!(
            opaque,
            vec![false, true, true, true, false],
            "a heredoc's body and its own terminator line are opaque; the \
             command that opens it and anything after it are not"
        );
    }

    #[test]
    fn preserves_indent_depth_is_true_only_for_python_and_yaml() {
        assert!(unbudgeted(SyntaxLanguage::Python).preserves_indent_depth());
        assert!(unbudgeted(SyntaxLanguage::Yaml).preserves_indent_depth());
        assert!(!unbudgeted(SyntaxLanguage::Rust).preserves_indent_depth());
    }

    #[test]
    fn fold_range_at_python_function_and_class_hide_the_whole_colon_block() {
        let mut syntax = unbudgeted(SyntaxLanguage::Python);
        syntax.reparse(
            "def hello():\n    x = 1\n    return x\n\nclass Foo:\n    def bar(self):\n        pass\n",
        );
        // Python has no dedicated closing-delimiter line, so the whole
        // body — including its last line — is hidden.
        assert_eq!(syntax.fold_range_at(0), Some((0, 2)));
        assert_eq!(syntax.fold_range_at(4), Some((4, 6)));
        // The nested `def bar(self):` is itself a header line too, for
        // the single statement inside it.
        assert_eq!(syntax.fold_range_at(5), Some((5, 6)));
    }

    #[test]
    fn fold_range_at_python_multiline_string() {
        let mut syntax = unbudgeted(SyntaxLanguage::Python);
        syntax.reparse("x = '''multi\nline\nstring'''\nafter\n");
        assert_eq!(syntax.fold_range_at(0), Some((0, 2)));
    }

    #[test]
    fn fold_range_at_json_object_and_array_keep_the_closing_delimiter_visible() {
        let mut syntax = unbudgeted(SyntaxLanguage::Json);
        syntax.reparse("{\n  \"a\": [\n    1,\n    2\n  ],\n  \"b\": {\n    \"c\": 1\n  }\n}\n");
        assert_eq!(syntax.fold_range_at(0), Some((0, 7)));
        assert_eq!(syntax.fold_range_at(1), Some((1, 3)));
        assert_eq!(syntax.fold_range_at(5), Some((5, 6)));
    }

    #[test]
    fn fold_range_at_markdown_sections_nest_and_swallow_a_trailing_blank_line() {
        let mut syntax = unbudgeted(SyntaxLanguage::Markdown);
        syntax.reparse("# Title\n\nSome text\n\n## Sub\n\nMore text\n\n# Title2\nend\n");
        assert_eq!(syntax.fold_range_at(0), Some((0, 7)));
        assert_eq!(syntax.fold_range_at(4), Some((4, 7)));
        assert_eq!(syntax.fold_range_at(8), Some((8, 9)));
    }

    #[test]
    fn fold_range_at_markdown_fenced_code_block_keeps_its_closing_fence_visible() {
        let mut syntax = unbudgeted(SyntaxLanguage::Markdown);
        syntax.reparse("# T\n\n```rust\nfn f() {}\nlet x = 1;\n```\n\ntext\n");
        assert_eq!(syntax.fold_range_at(2), Some((2, 4)));
    }

    #[test]
    fn fold_range_at_is_none_before_any_parse() {
        let syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
        assert_eq!(syntax.fold_range_at(0), None);
    }

    #[test]
    fn fold_range_at_is_none_for_a_language_with_no_fold_kinds() {
        // Lua has no `fold_node_kinds` entries (yet); every line reports
        // no fold rather than, say, panicking on an unhandled kind.
        let mut syntax = unbudgeted(SyntaxLanguage::Lua);
        syntax.reparse("function hello()\n    local x = 42\nend\n");
        assert_eq!(syntax.fold_range_at(0), None);
    }

    #[test]
    fn fold_range_at_tracks_an_incremental_edit_without_a_full_reparse() {
        let mut syntax = unbudgeted(SyntaxLanguage::Rust);
        syntax.reparse("fn main() {\n    let x = 1;\n}\nafter\n");
        assert_eq!(syntax.fold_range_at(0), Some((0, 1)));

        // Insert a second statement into the body through the same
        // incremental path every keystroke uses; the fold range must grow
        // to match the now-longer body, read straight off the
        // incrementally reparsed tree rather than any stale cache.
        syntax
            .apply_edit(&Edit::insert(Pos::new(1, 14), "\n    let y = 2;"))
            .unwrap();
        assert_eq!(syntax.stats().full_parses, 1);
        assert_eq!(syntax.fold_range_at(0), Some((0, 2)));
    }

    /// A clock that reports its parse attempt already over budget from the
    /// very first check — every [`Syntax::try_parse`] call driven by it
    /// goes [`SyntaxReparseOutcome::Stale`] immediately, so a pending
    /// seed inspected right after is exactly what the seed-widening logic
    /// computed, with none of [`Syntax::finish_incremental`]'s own further
    /// widening (that only runs once a parse actually completes).
    struct AlwaysStale;

    impl ParseClock for AlwaysStale {
        fn start(&mut self) {}
        fn elapsed(&mut self) -> Duration {
            Duration::from_secs(1)
        }
    }

    /// Reproduces the exact mix-up [`widen_seed`]'s own frame bug produced:
    /// edit 1 inserts 10 bytes at byte 1000 and goes stale, recording its
    /// seed in the byte frame of the text *after* that edit — `(1000,
    /// 1010)`. Edit 2 then inserts 100 bytes at byte 0, which shifts every
    /// byte at or after 0 (including edit 1's own bytes) forward by 100.
    ///
    /// The seed [`Syntax::continue_parse`] eventually resumes from must
    /// cover edit 1's bytes at their *current* position, `[1100, 1110)`,
    /// not the stale `[1000, 1010)` they were first recorded at — missing
    /// that would leave `SyntaxReparseOutcome::Incremental`'s own
    /// rehighlight bound unable to see edit 1 at all once the parse
    /// finishes.
    #[test]
    fn a_pending_seed_is_shifted_through_a_later_edit_before_being_widened() {
        // Enough statements that tree-sitter's own internal parse-action
        // counter — which drives the progress callback every 100
        // operations, regardless of wall time — gets checked at least
        // once per attempt below; a short or trivial input can finish
        // before the callback is ever consulted, which would make
        // `AlwaysStale` a no-op.
        let mut text = String::from("fn f() {\n");
        for i in 0..2000 {
            text.push_str(&format!("    let v{i} = {i};\n"));
        }
        text.push_str("}\n");

        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
        // Builds a base tree with the budget off, so this first parse
        // always completes no matter how the progress callback would
        // answer — only the two edits below need to go stale.
        syntax.set_parse_budget(None);
        assert_eq!(syntax.reparse(&text), SyntaxReparseOutcome::Full);

        syntax.set_parse_budget(Some(Duration::from_millis(1)));
        syntax.set_parse_clock(Box::new(AlwaysStale));

        // Byte-splice directly (every char here is ASCII, so any index is
        // a char boundary) and reparse by diffing text — avoids any
        // row/column arithmetic, so the inserted byte offsets below are
        // exact. The inserted markers (`~`, `#`) appear nowhere else in
        // `text`, so `compute_edit`'s own longest-common-prefix/suffix
        // scan can't accidentally extend past the real edit boundary.
        let mut after_edit1 = text.clone();
        after_edit1.insert_str(1000, "~~~~~~~~~~");
        assert!(matches!(
            syntax.reparse_incremental(&after_edit1),
            SyntaxReparseOutcome::Stale { .. }
        ));
        assert_eq!(
            syntax.pending.map(|p| (p.seed_start, p.seed_end)),
            Some((1000, 1010)),
            "edit 1's own seed, in the frame of the text it produced"
        );

        let mut after_edit2 = after_edit1.clone();
        after_edit2.insert_str(0, &"#".repeat(100));
        assert!(matches!(
            syntax.reparse_incremental(&after_edit2),
            SyntaxReparseOutcome::Stale { .. }
        ));
        assert_eq!(
            syntax.pending.map(|p| (p.seed_start, p.seed_end)),
            Some((0, 1110)),
            "must cover edit 1's bytes shifted by edit 2's own 100-byte insert, \
             not the stale (0, 1010) an unshifted union would produce"
        );
    }

    #[test]
    fn shift_byte_through_edit_passes_through_untouched_offsets() {
        let edit = InputEdit {
            start_byte: 10,
            old_end_byte: 20,
            new_end_byte: 15,
            start_position: Point::new(0, 10),
            old_end_position: Point::new(0, 20),
            new_end_position: Point::new(0, 15),
        };
        // At or before the edit's own start: untouched either way.
        assert_eq!(shift_byte_through_edit(5, &edit, false), 5);
        assert_eq!(shift_byte_through_edit(10, &edit, true), 10);
        // At or after the edit's old end: shifted by its byte delta (here
        // a deletion, so the shift is backward).
        assert_eq!(shift_byte_through_edit(30, &edit, false), 25);
        // Strictly inside the replaced span has no exact image in the new
        // frame; pick the conservative (widening) side per role.
        assert_eq!(shift_byte_through_edit(12, &edit, false), 10);
        assert_eq!(shift_byte_through_edit(12, &edit, true), 15);
    }
}
