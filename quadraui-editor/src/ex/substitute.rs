//! `:s` / `:substitute` — search-and-replace over a range, built on
//! `quadraui-vim`'s `vim_regex` pattern translator.

use quadraui_text::{Edit, Effect, Pos, Range};
use quadraui_vim::vim_regex::{self, Captures, Compiled};

use crate::document::Document;

use super::range::{self, LineRange};
use super::ExState;

/// `:s[ubstitute][!]/pattern/replacement/[flags] [count]`.
///
/// `bang` is accepted but unused: real vim's `:s!` toggles the `'gdefault'`
/// option's sense, which this crate doesn't model (there's no `:set
/// gdefault` here) — bare `g` in `flags` already means "every match on the
/// line", so `bang` has nothing left to flip.
pub fn substitute(
    range: &LineRange,
    args: &str,
    bang: bool,
    state: &mut ExState,
    doc: &mut Document,
) -> Result<Vec<Effect>, String> {
    let _ = bang;
    let plan = SubstitutePlan::parse(args, state)?;
    apply_plan(range, &plan, state, doc)
}

/// `:&[&]` (`:h :&`) — repeats the last `:s` call's own pattern and
/// replacement with a new `[flags] [count]`, never a pattern of its own
/// (real vim's `:&` takes none). `keep_flags` is `:&&`'s own difference
/// from a bare `:&`: it merges in the previous call's own flags first,
/// the same way the `&` flag letter inside `:s` itself does — see
/// [`SubstitutePlan::repeat`].
pub(super) fn repeat_last(
    range: &LineRange,
    args: &str,
    keep_flags: bool,
    state: &mut ExState,
    doc: &mut Document,
) -> Result<Vec<Effect>, String> {
    let plan = SubstitutePlan::repeat(args, keep_flags, state)?;
    apply_plan(range, &plan, state, doc)
}

/// [`substitute`]/[`repeat_last`]'s shared body, once a [`SubstitutePlan`]
/// is in hand: resolves `range`, applies `plan` one document line at a
/// time ([`apply_line_match`]) or, for a pattern that can span lines
/// ([`SubstitutePlan::spans_lines`]), over as many as it needs
/// ([`apply_window_match`]) — and leaves the cursor where vim does.
fn apply_plan(
    range: &LineRange,
    plan: &SubstitutePlan,
    state: &mut ExState,
    doc: &mut Document,
) -> Result<Vec<Effect>, String> {
    let (start, end) =
        range::resolve_range(range, (state.current_line, state.current_line), state, doc)?;
    let (start, end) = match plan.count {
        // `[count]` restarts the range at the *last* line of whatever was
        // given (the cursor line when none was), running `count` lines
        // from there — vim's own `:h :s_flags` "[count]" paragraph.
        Some(count) if count > 0 => {
            let last = doc.line_count().saturating_sub(1);
            (end, (end + count - 1).min(last))
        }
        _ => (start, end),
    };

    if plan.count_only {
        let texts = (start..=end).filter_map(|line| doc.line(line).map(|t| t.into_owned()));
        return Ok(plan.count_report(texts));
    }

    let mut last_matched: Option<usize> = None;
    // Every matched line's own replacement can change how many physical
    // document lines sit where it used to be: a literal `\r` in the
    // replacement splits it into several (`net_line_delta` goes up), and a
    // pattern that spans lines ([`SubstitutePlan::spans_lines`]) can
    // consume and merge several lines into fewer (`net_line_delta` goes
    // down). Every matched line's own index is at most `line` (the
    // definition [`last_matched`] tracks), so every one of these deltas —
    // whichever matched line produced it — lands at or above `line`'s own
    // final position and all shift it by the same net amount.
    let mut net_line_delta: isize = 0;
    // Descending so a replacement that changes how many physical lines sit
    // where a match used to be — more, from a split `\r`, or fewer, from a
    // multi-line match's merge — never shifts a not-yet-processed line's
    // index: every line this loop still has to visit sits above the one
    // just edited.
    for line in (start..=end).rev() {
        let delta = if plan.spans_lines() {
            apply_window_match(line, plan, doc)?
        } else {
            apply_line_match(line, plan, doc)?
        };
        let Some(delta) = delta else {
            continue;
        };
        // The loop runs in descending order, but vim leaves the cursor on
        // the *highest* substituted line — track the max seen regardless
        // of visit order rather than just the last one.
        last_matched = Some(last_matched.map_or(line, |prev| prev.max(line)));
        net_line_delta += delta;
    }

    match last_matched {
        Some(line) => {
            let target = (line as isize + net_line_delta).max(0) as usize;
            let target = target.min(doc.line_count().saturating_sub(1));
            state.current_line = target;
            // `:s` is a jump motion (`:h jump-motions`) that leaves the
            // cursor on the first non-blank of the last substituted line.
            let col = doc.line(target).map_or(0, |text| {
                text.chars().take_while(|c| *c == ' ' || *c == '\t').count()
            });
            Ok(vec![Effect::Jump {
                file: None,
                pos: Pos::new(target, col),
            }])
        }
        None => Ok(plan.not_found()),
    }
}

/// One `:s` turn over a single document line, for a pattern that can never
/// match more than one line's own text (`!plan.spans_lines()`) — the
/// common case. Returns the net document-line delta this turn's edit
/// produced (the replacement's own embedded `\r`-split newlines, since
/// exactly one line was consumed), or `None` when `line` had no match.
fn apply_line_match(
    line: usize,
    plan: &SubstitutePlan,
    doc: &mut Document,
) -> Result<Option<isize>, String> {
    let Some(text) = doc.line(line) else {
        return Ok(None);
    };
    let text = text.into_owned();
    let Some(new_text) = plan.apply(&text) else {
        return Ok(None);
    };
    let delta = new_text.matches('\n').count() as isize;
    let old_len = text.chars().count();
    doc.apply(Edit::delete(Range::new(
        Pos::new(line, 0),
        Pos::new(line, old_len),
    )))
    .map_err(|e| e.to_string())?;
    doc.apply(Edit::insert(Pos::new(line, 0), new_text))
        .map_err(|e| e.to_string())?;
    Ok(Some(delta))
}

/// One `:s` turn for a pattern that can match across a line boundary
/// (`plan.spans_lines()` — a literal `\n`, or a `\_`-prefixed atom or
/// class, per [`quadraui_vim::vim_regex::Compiled::spans_lines`]).
///
/// `line`'s own text can never hold such a match on its own, so this pools
/// it together with every line below it through the end of the document
/// (the furthest a match starting on `line` could possibly reach) and
/// matches against that joined text instead. A match found there only
/// belongs to `line`'s own turn if it *starts* within `line`'s own text —
/// one starting further down is that later line's own turn, left for this
/// same outer loop to find once it gets there — so a pool match starting
/// past `line`'s own length is rejected outright, both for the first
/// match and, when [`SubstitutePlan`] carries the `g` flag, for every
/// further match the same global walk [`apply_substitution`] does for a
/// single line finds in the pool.
///
/// On a match, every whole physical line the match (and any further `g`
/// matches, by the same rule) consumed is deleted and replaced by one
/// block of text: the replacement(s) expanded in place of what matched,
/// plus whatever of the last consumed line's own text came after the
/// final match ended. Returns the net document-line delta this produced
/// (new lines in that block, minus the lines it replaced), or `None` when
/// `line` had no match.
fn apply_window_match(
    line: usize,
    plan: &SubstitutePlan,
    doc: &mut Document,
) -> Result<Option<isize>, String> {
    let Some(first_line_text) = doc.line(line) else {
        return Ok(None);
    };
    let first_line_text = first_line_text.into_owned();
    // The byte offset `first_line_text`'s own trailing `\n` sits at once
    // it's joined with whatever follows — a match starting at or before
    // this offset still starts on `line` itself.
    let boundary = first_line_text.len();
    let last_doc_line = doc.line_count().saturating_sub(1);
    let mut pool = first_line_text;
    for l in (line + 1)..=last_doc_line {
        let Some(text) = doc.line(l) else {
            break;
        };
        pool.push('\n');
        pool.push_str(&text);
    }

    let mut out = String::new();
    let mut tail = 0usize;
    let mut pos = 0usize;
    let mut matched = false;
    while let Some(caps) = plan.compiled.captures_at(&pool, pos) {
        let (mstart, mend) = plan.compiled.span(&caps);
        if mstart > boundary {
            // Starts on a line below `line` — that line's own turn, not
            // this one's.
            break;
        }
        out.push_str(&pool[tail..mstart]);
        out.push_str(&expand_replacement(
            &plan.replacement,
            &caps,
            &plan.compiled,
        ));
        tail = mend;
        matched = true;
        if !plan.global {
            break;
        }
        pos = if mstart == mend { mend + 1 } else { mend };
        while pos < pool.len() && !pool.is_char_boundary(pos) {
            pos += 1;
        }
        if pos > pool.len() {
            break;
        }
    }
    if !matched {
        return Ok(None);
    }

    // The unmatched remainder of the last line this consumed: from `tail`
    // through that line's own end (its next `\n` in the pool, or the
    // pool's own end for the document's last line).
    let suffix_end = pool[tail..].find('\n').map_or(pool.len(), |i| tail + i);
    let new_text = format!("{out}{}", &pool[tail..suffix_end]);

    let lines_consumed = pool[..suffix_end].matches('\n').count() + 1;
    let lines_produced = new_text.matches('\n').count() + 1;
    let last_line = line + lines_consumed - 1;
    let end_col = doc.line(last_line).map_or(0, |t| t.chars().count());

    doc.apply(Edit::delete(Range::new(
        Pos::new(line, 0),
        Pos::new(last_line, end_col),
    )))
    .map_err(|e| e.to_string())?;
    doc.apply(Edit::insert(Pos::new(line, 0), new_text))
        .map_err(|e| e.to_string())?;

    Ok(Some(lines_produced as isize - lines_consumed as isize))
}

/// One `:s` call's arguments, parsed and compiled, independent of what
/// the substitution runs over — a [`Document`]'s lines ([`substitute`])
/// or a host domain's cells ([`super::domain`]). Parsing also records the
/// call in [`ExState::last_pattern`]/[`ExState::last_substitution`], the
/// same as vim does before touching any text.
pub(super) struct SubstitutePlan {
    compiled: Compiled,
    pattern: String,
    /// The replacement with every unescaped `~` already expanded to the
    /// previous call's replacement ([`expand_tilde`]).
    replacement: String,
    global: bool,
    no_error: bool,
    /// The `n` flag: report the match count instead of substituting.
    pub count_only: bool,
    /// The trailing `[count]`, if given.
    pub count: Option<usize>,
}

impl SubstitutePlan {
    pub(super) fn parse(args: &str, state: &mut ExState) -> Result<Self, String> {
        let trimmed = args.trim_start();
        let starts_bare = trimmed
            .chars()
            .next()
            .map(|c| c.is_alphanumeric())
            .unwrap_or(true);

        let (pattern, replacement, flags_and_count) = if starts_bare {
            let (pattern, replacement, _) = state
                .last_substitution
                .clone()
                .ok_or_else(|| "E33: No previous substitute regular expression".to_string())?;
            (pattern, replacement, trimmed.to_string())
        } else {
            let delim = trimmed.chars().next().expect("checked non-empty above");
            let body = &trimmed[delim.len_utf8()..];
            let parts = split_delimited(body, delim, 3);
            let pattern = parts.first().cloned().unwrap_or_default();
            let pattern = if pattern.is_empty() {
                state
                    .last_pattern
                    .clone()
                    .ok_or_else(|| "E35: No previous regular expression".to_string())?
            } else {
                pattern
            };
            let replacement = parts.get(1).cloned().unwrap_or_default();
            let flags_and_count = parts.get(2).cloned().unwrap_or_default();
            (pattern, replacement, flags_and_count)
        };

        Self::build(pattern, replacement, &flags_and_count, state)
    }

    /// `:&[&]` (`:h :&`): the bare-repeat branch [`Self::parse`] takes
    /// when `args` starts with an alphanumeric (or is empty) is this
    /// exact same shape, but `:&`'s own grammar never has a pattern of
    /// its own to make that conditional on — it always reuses
    /// [`ExState::last_substitution`], even for the one case `args` can
    /// still start with something else (a bare `[count]` with no flag
    /// letters in front of it). `keep_flags` is `:&&`'s own difference
    /// from a bare `:&`: it merges in the previous call's own flags
    /// first, the same way the `&` flag letter inside `:s` itself does —
    /// [`ampersand_args`] does that merge safely around a leading
    /// `[count]` with no flags of its own.
    pub(super) fn repeat(
        args: &str,
        keep_flags: bool,
        state: &mut ExState,
    ) -> Result<Self, String> {
        let (pattern, replacement, _) = state
            .last_substitution
            .clone()
            .ok_or_else(|| "E33: No previous substitute regular expression".to_string())?;
        let merged = if keep_flags {
            ampersand_args(args)
        } else {
            args.trim_start().to_string()
        };
        Self::build(pattern, replacement, &merged, state)
    }

    /// The common tail [`Self::parse`]'s two branches and [`Self::repeat`]
    /// all finish with, once a pattern and replacement are in hand: flag/
    /// count parsing, validation, recording this call onto
    /// [`ExState::last_pattern`]/[`ExState::last_substitution`], and
    /// compiling the pattern.
    fn build(
        pattern: String,
        replacement: String,
        flags_and_count: &str,
        state: &mut ExState,
    ) -> Result<Self, String> {
        let (letters, count) = parse_flags_and_count(flags_and_count, state)?;
        validate_flags(&letters)?;

        // `~` expands to the *previous* call's replacement before this
        // call overwrites it, and the expanded string is what's recorded,
        // so a later `~` or `g&` reuses the text this call substituted.
        let previous = state.last_substitution.as_ref().map(|(_, r, _)| r.as_str());
        let replacement = expand_tilde(&replacement, previous);

        state.last_pattern = Some(pattern.clone());
        state.last_substitution = Some((pattern.clone(), replacement.clone(), letters.clone()));

        let ignorecase = letters.contains('i') && !letters.contains('I');
        let compiled = vim_regex::compile_with_keyword_class(
            &pattern,
            ignorecase,
            false,
            false,
            "",
            None,
            ("0-9A-Za-z_", "A-Za-z_"),
            true,
        )?;

        Ok(Self {
            compiled,
            pattern,
            replacement,
            global: letters.contains('g'),
            no_error: letters.contains('e'),
            count_only: letters.contains('n'),
            count,
        })
    }

    /// Can a match of this call's pattern consume the `\n` that joins two
    /// document lines, and so never fit inside one line's own text?
    /// [`apply_plan`] uses this to switch [`apply_window_match`] in for
    /// [`apply_line_match`].
    pub(super) fn spans_lines(&self) -> bool {
        self.compiled.spans_lines
    }

    /// `text` with this call's substitution applied, or `None` if the
    /// pattern never matched it.
    pub(super) fn apply(&self, text: &str) -> Option<String> {
        apply_substitution(&self.compiled, text, &self.replacement, self.global)
    }

    /// The `n` flag's report over `texts` (one per line or cell).
    pub(super) fn count_report(&self, texts: impl Iterator<Item = String>) -> Vec<Effect> {
        let mut matches = 0usize;
        let mut lines_matched = 0usize;
        for text in texts {
            let n = count_matches(&self.compiled, &text, self.global);
            if n > 0 {
                matches += n;
                lines_matched += 1;
            }
        }
        vec![Effect::Message(format!(
            "{matches} match{} on {lines_matched} line{}",
            if matches == 1 { "" } else { "es" },
            if lines_matched == 1 { "" } else { "s" },
        ))]
    }

    /// What a call that matched nothing reports: nothing under the `e`
    /// flag, `E486` otherwise.
    pub(super) fn not_found(&self) -> Vec<Effect> {
        if self.no_error {
            Vec::new()
        } else {
            vec![Effect::Message(format!(
                "E486: Pattern not found: {}",
                self.pattern
            ))]
        }
    }
}

/// Splits a `:s` trailing `[flags] [count]` string into its flag letters
/// and optional count, merging in the previous call's flags first when
/// `&` is among them (vim's own "keep the previous flags" spelling).
fn parse_flags_and_count(raw: &str, state: &ExState) -> Result<(String, Option<usize>), String> {
    let mut tokens = raw.split_whitespace();
    let first = tokens.next().unwrap_or("");
    // `[count]` has no flag letters of its own (`:s/a/b/ 2`); when it's
    // given alongside real flags, it's the *second* token
    // (`:s/a/b/gn 2`) rather than the first.
    let is_count = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    let (mut letters, count_token) = if is_count(first) {
        (String::new(), Some(first))
    } else {
        (first.to_string(), tokens.next())
    };
    let count = match count_token {
        Some(tok) => Some(
            tok.parse::<usize>()
                .map_err(|_| format!("E488: Trailing characters: {tok}"))?,
        ),
        None => None,
    };
    if tokens.next().is_some() {
        return Err(format!("E488: Trailing characters: {raw}"));
    }

    if letters.contains('&') {
        // With no previous call there are no flags to keep, and vim runs
        // the substitution with none rather than erroring.
        let prev_flags = state
            .last_substitution
            .as_ref()
            .map_or("", |(_, _, flags)| flags.as_str());
        let mut merged: Vec<char> = letters.chars().filter(|&c| c != '&').collect();
        for c in prev_flags.chars() {
            if !merged.contains(&c) {
                merged.push(c);
            }
        }
        letters = merged.into_iter().collect();
    }
    Ok((letters, count))
}

/// [`SubstitutePlan::repeat`]'s own argument rewrite for `:&&`: forces
/// the `&` flag letter (`:h :&`'s "keep flags") into `args`'s own leading
/// run of flag letters, so [`parse_flags_and_count`]'s existing
/// `&`-merge branch does the actual work — inserted as a run of just `&`
/// when `args` has no flag letters of its own (a bare `:&&`, or one with
/// only a trailing `[count]`), so a count stays its own separate token
/// rather than being swallowed into the inserted `&` (`"&2"` would parse
/// as the single, invalid flag letter `2` glued onto `&`, not `&` plus a
/// `[count]` of `2`).
fn ampersand_args(args: &str) -> String {
    let trimmed = args.trim_start();
    let first = trimmed.split_whitespace().next().unwrap_or("");
    let is_count = !first.is_empty() && first.chars().all(|c| c.is_ascii_digit());
    if first.is_empty() || is_count {
        format!("& {trimmed}")
    } else {
        format!("&{trimmed}")
    }
}

/// Rejects any `:s` flag letter this crate doesn't give a real meaning to
/// — silently running (or silently skipping) a destructive substitute
/// because an unsupported flag was ignored is not acceptable, so an
/// unrecognised letter is an error rather than a no-op. `c` (confirm each
/// match interactively) parses as a real flag but always errors: this
/// layer has no UI to drive a confirmation prompt through.
fn validate_flags(letters: &str) -> Result<(), String> {
    for c in letters.chars() {
        match c {
            'g' | 'i' | 'I' | 'n' | 'e' => {}
            'c' => return Err("E481: the c (confirm) flag needs an interactive UI, which this ex layer doesn't have".to_string()),
            other => return Err(format!("E475: Invalid argument: {other}")),
        }
    }
    Ok(())
}

/// Counts every match (or just the first, unless `global`) of `compiled`
/// in `text` — the `n` flag's "count, don't substitute" behaviour, so it
/// shares [`apply_substitution`]'s own walk over match positions without
/// building a replaced string.
fn count_matches(compiled: &Compiled, text: &str, global: bool) -> usize {
    let mut pos = 0usize;
    let mut count = 0usize;
    while let Some(caps) = compiled.captures_at(text, pos) {
        let (mstart, mend) = compiled.span(&caps);
        count += 1;
        if !global {
            break;
        }
        pos = if mstart == mend { mend + 1 } else { mend };
        while pos < text.len() && !text.is_char_boundary(pos) {
            pos += 1;
        }
        if pos >= text.len() {
            break;
        }
    }
    count
}

/// Replaces every match (or just the first, unless `global`) of `compiled`
/// in `text` with `replacement`, expanded per match. `None` if `compiled`
/// never matched at all.
///
/// A matched position is only ever retried once more after an empty
/// (zero-width) match before giving up at `text.len()` — matching vim's
/// own `g`-flag walk, which never re-attempts a zero-width match exactly
/// at the line's end once it has already advanced there (`:s/x*/-/g` on
/// `"abc"` gives `-a-b-c`, not `-a-b-c-`).
fn apply_substitution(
    compiled: &Compiled,
    text: &str,
    replacement: &str,
    global: bool,
) -> Option<String> {
    let mut out = String::new();
    let mut tail = 0usize;
    let mut pos = 0usize;
    let mut matched = false;
    while let Some(caps) = compiled.captures_at(text, pos) {
        let (mstart, mend) = compiled.span(&caps);
        out.push_str(&text[tail..mstart]);
        out.push_str(&expand_replacement(replacement, &caps, compiled));
        tail = mend;
        matched = true;
        if !global {
            break;
        }
        pos = if mstart == mend { mend + 1 } else { mend };
        while pos < text.len() && !text.is_char_boundary(pos) {
            pos += 1;
        }
        if pos >= text.len() {
            break;
        }
    }
    if !matched {
        return None;
    }
    out.push_str(&text[tail..]);
    Some(out)
}

/// A `\U`/`\L`-style persistent case modifier, or `\u`/`\l`'s one-shot
/// (next character only) version, tracked while expanding a `:s`
/// replacement string.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CaseMode {
    None,
    Upper,
    Lower,
}

impl CaseMode {
    fn apply(self, c: char) -> char {
        match self {
            CaseMode::None => c,
            CaseMode::Upper => c.to_ascii_uppercase(),
            CaseMode::Lower => c.to_ascii_lowercase(),
        }
    }
}

/// Pushes `s` onto `out`, case-folding its first character by `one_shot`
/// (consuming it) if set, and every character — including that first one
/// when `one_shot` was `None` — by the persistent `mode`.
fn push_cased(out: &mut String, s: &str, mode: CaseMode, one_shot: &mut Option<CaseMode>) {
    for c in s.chars() {
        let cased = match one_shot.take() {
            Some(shot) => shot.apply(c),
            None => mode.apply(c),
        };
        out.push(cased);
    }
}

/// Expands `&`, `~`, `\0`..`\9`, `\r`, `\n`, `\t`, `\u`, `\U`, `\l`, `\L`,
/// `\e`/`\E`, `\&`, `\~`, `\\` in a `:s` replacement string against one
/// match's captures. `\1`..`\9` go through [`Compiled::group_map`] since
/// `\zs`/`\ze` can inject a group ahead of the pattern's own, renumbering
/// them. An unescaped `~` never reaches here — [`expand_tilde`] has
/// already replaced it with the previous call's replacement.
fn expand_replacement(replacement: &str, caps: &Captures, compiled: &Compiled) -> String {
    let mut out = String::new();
    let mut mode = CaseMode::None;
    let mut one_shot: Option<CaseMode> = None;
    let mut chars = replacement.chars();
    while let Some(c) = chars.next() {
        if c == '&' {
            if let Some(m) = caps.get(0) {
                push_cased(&mut out, m.as_str(), mode, &mut one_shot);
            }
            continue;
        }
        if c != '\\' {
            let cased = match one_shot.take() {
                Some(shot) => shot.apply(c),
                None => mode.apply(c),
            };
            out.push(cased);
            continue;
        }
        match chars.next() {
            Some(d) if d.is_ascii_digit() => {
                let n = d as usize - '0' as usize;
                let group = if n == 0 {
                    Some(0)
                } else {
                    compiled.group_map.get(n).copied()
                };
                if let Some(m) = group.and_then(|g| caps.get(g)) {
                    push_cased(&mut out, m.as_str(), mode, &mut one_shot);
                }
            }
            Some('r') => out.push('\n'),
            Some('n') => out.push('\0'),
            Some('t') => out.push('\t'),
            Some('u') => one_shot = Some(CaseMode::Upper),
            Some('l') => one_shot = Some(CaseMode::Lower),
            Some('U') => {
                mode = CaseMode::Upper;
                one_shot = None;
            }
            Some('L') => {
                mode = CaseMode::Lower;
                one_shot = None;
            }
            Some('e') | Some('E') => mode = CaseMode::None,
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// Vim's `regtilde`: replaces every unescaped `~` in `replacement` with
/// `previous` (the last `:s` call's own replacement, already expanded the
/// same way), as replacement source — so a `&` or `\1` inside `previous`
/// still means the match or a group here. `\~` and every other backslash
/// pair are kept as written for [`expand_replacement`] to interpret.
/// `None` (no previous call) expands `~` to nothing.
fn expand_tilde(replacement: &str, previous: Option<&str>) -> String {
    let mut out = String::new();
    let mut chars = replacement.chars();
    while let Some(c) = chars.next() {
        match c {
            '~' => out.push_str(previous.unwrap_or("")),
            '\\' => {
                out.push('\\');
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// Splits `s` on the first `max_parts - 1` unescaped occurrences of
/// `delim`, leaving any further ones in the final part. A `\` immediately
/// before `delim` (or any other char) is kept verbatim rather than
/// stripped — this crate's replacement expansion and `vim_regex`'s own
/// pattern translator each interpret their own backslash escapes, so this
/// split must not consume one first.
pub(super) fn split_delimited(s: &str, delim: char, max_parts: usize) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            current.push(c);
            if let Some(next) = chars.next() {
                current.push(next);
            }
            continue;
        }
        if c == delim && parts.len() + 1 < max_parts {
            parts.push(std::mem::take(&mut current));
            continue;
        }
        current.push(c);
    }
    parts.push(current);
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::UndoKind;

    fn state() -> ExState {
        ExState::new()
    }

    #[test]
    fn plain_substitute_replaces_the_first_match_on_the_current_line() {
        let mut doc = Document::from_text("foo foo", UndoKind::Linear);
        let mut st = state();
        let effects =
            substitute(&LineRange::Default, "/foo/bar/", false, &mut st, &mut doc).unwrap();
        assert_eq!(
            effects,
            vec![Effect::Jump {
                file: None,
                pos: Pos::new(0, 0)
            }]
        );
        assert_eq!(doc.text(), "bar foo");
    }

    #[test]
    fn the_cursor_jump_lands_on_the_last_substituted_lines_first_non_blank() {
        let mut doc = Document::from_text("a\n  a\nx", UndoKind::Linear);
        let mut st = state();
        let (range, _) = range::parse_range("%");
        let effects = substitute(&range, "/a/b/", false, &mut st, &mut doc).unwrap();
        assert_eq!(
            effects,
            vec![Effect::Jump {
                file: None,
                pos: Pos::new(1, 2)
            }]
        );
    }

    #[test]
    fn g_flag_replaces_every_match_on_the_line() {
        let mut doc = Document::from_text("foo foo foo", UndoKind::Linear);
        let mut st = state();
        substitute(&LineRange::Default, "/foo/bar/g", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "bar bar bar");
    }

    #[test]
    fn a_pattern_spanning_two_lines_keeps_the_text_around_the_match() {
        let mut doc = Document::from_text("xxfoo\nbarZZZ", UndoKind::Linear);
        let mut st = state();
        substitute(
            &LineRange::Default,
            "/foo\\nbar/Q/",
            false,
            &mut st,
            &mut doc,
        )
        .unwrap();
        assert_eq!(doc.text(), "xxQZZZ");
    }

    #[test]
    fn a_pattern_spanning_lines_merges_every_line_it_crosses_in_range() {
        let mut doc = Document::from_text("a\nb\nc\nd", UndoKind::Linear);
        let mut st = state();
        let (range, _) = range::parse_range("%");
        substitute(&range, "/\\n//", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "abcd");
    }

    #[test]
    fn a_negated_class_in_a_spanning_pattern_does_not_run_past_the_next_line() {
        // `\S` (negated) must not itself cross the line boundary it's
        // matched through via the leading `\n` — only the `\n` atom joins
        // "a" to "bc"; `\S\+` then stops at "bc"'s own end instead of
        // continuing to consume "de" on the line after that.
        let mut doc = Document::from_text("a\nbc\nde", UndoKind::Linear);
        let mut st = state();
        let (range, _) = range::parse_range("%");
        substitute(&range, r"/a\n\S\+/X/", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "X\nde");
    }

    #[test]
    fn a_negated_collection_in_a_spanning_pattern_does_not_run_past_the_next_line() {
        let mut doc = Document::from_text(",\nfoo;\nbar", UndoKind::Linear);
        let mut st = state();
        let (range, _) = range::parse_range("%");
        substitute(&range, r"/,\n[^;]*/X/", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "X;\nbar");
    }

    #[test]
    fn a_spanning_pattern_with_no_match_leaves_the_buffer_alone() {
        let mut doc = Document::from_text("foo\nbaz", UndoKind::Linear);
        let mut st = state();
        let effects = substitute(
            &LineRange::Default,
            "/foo\\nbar/Q/",
            false,
            &mut st,
            &mut doc,
        )
        .unwrap();
        assert_eq!(doc.text(), "foo\nbaz");
        assert!(matches!(effects.as_slice(), [Effect::Message(_)]));
    }

    #[test]
    fn whole_file_range_with_backreferences() {
        let mut doc = Document::from_text("ab\ncd", UndoKind::Linear);
        let mut st = state();
        let (range, _) = range::parse_range("%");
        substitute(&range, r"/\(a\)\(b\)/\2\1/", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "ba\ncd");
    }

    #[test]
    fn a_non_slash_delimiter_is_honoured() {
        let mut doc = Document::from_text("a/b", UndoKind::Linear);
        let mut st = state();
        substitute(&LineRange::Default, "#a/b#x#", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "x");
    }

    #[test]
    fn a_bare_s_repeats_the_last_substitution() {
        let mut doc = Document::from_text("foo\nfoo", UndoKind::Linear);
        let mut st = state();
        substitute(&LineRange::Default, "/foo/bar/", false, &mut st, &mut doc).unwrap();
        st.current_line = 1;
        let (range, _) = range::parse_range("");
        substitute(&range, "", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "bar\nbar");
    }

    #[test]
    fn no_match_reports_a_message_and_leaves_the_text_alone() {
        let mut doc = Document::from_text("hello", UndoKind::Linear);
        let mut st = state();
        let effects = substitute(&LineRange::Default, "/zzz/y/", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "hello");
        assert!(matches!(effects.as_slice(), [Effect::Message(_)]));
    }

    #[test]
    fn n_flag_counts_matches_without_editing_the_buffer() {
        let mut doc = Document::from_text("a a", UndoKind::Linear);
        let mut st = state();
        let effects = substitute(&LineRange::Default, "/a/b/gn", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "a a", "n must never edit the buffer");
        assert!(matches!(effects.as_slice(), [Effect::Message(_)]));
    }

    #[test]
    fn e_flag_suppresses_the_no_match_message() {
        let mut doc = Document::from_text("a", UndoKind::Linear);
        let mut st = state();
        let effects = substitute(&LineRange::Default, "/z/b/e", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "a");
        assert!(effects.is_empty());
    }

    #[test]
    fn c_flag_is_rejected_rather_than_silently_applied() {
        let mut doc = Document::from_text("a", UndoKind::Linear);
        let mut st = state();
        let err = substitute(&LineRange::Default, "/a/b/c", false, &mut st, &mut doc).unwrap_err();
        assert!(err.contains("E481"));
        assert_eq!(doc.text(), "a", "a rejected flag must not touch the buffer");
    }

    #[test]
    fn an_unknown_flag_letter_is_rejected() {
        let mut doc = Document::from_text("a", UndoKind::Linear);
        let mut st = state();
        let err = substitute(&LineRange::Default, "/a/b/z", false, &mut st, &mut doc).unwrap_err();
        assert!(err.contains("E475"));
    }

    #[test]
    fn ampersand_flag_merges_in_the_previous_calls_flags() {
        let mut doc = Document::from_text("a a\na a", UndoKind::Linear);
        let mut st = state();
        substitute(&LineRange::Default, "/a/b/g", false, &mut st, &mut doc).unwrap();
        st.current_line = 1;
        // New pattern/replacement, no `g` of its own — `&` pulls in the
        // previous call's `g`, so both `a`s on this line change too.
        substitute(&LineRange::Default, "/a/c/&", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "b b\nc c");
    }

    #[test]
    fn count_restarts_the_range_at_the_last_line_and_runs_that_many_lines() {
        let mut doc = Document::from_text("a\na\na\na", UndoKind::Linear);
        let mut st = state();
        substitute(&LineRange::Default, "/a/b/ 2", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "b\nb\na\na");
        assert_eq!(st.current_line, 1);
    }

    #[test]
    fn count_with_an_explicit_range_starts_from_the_ranges_last_line() {
        let mut doc = Document::from_text("a\na\na\na", UndoKind::Linear);
        let mut st = state();
        let (range, rest) = range::parse_range("2");
        substitute(&range, &format!("{rest}/a/b/ 2"), false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "a\nb\nb\na");
        assert_eq!(st.current_line, 2);
    }

    #[test]
    fn case_modifiers_transform_the_replacement() {
        let mut doc = Document::from_text("foo", UndoKind::Linear);
        let mut st = state();
        substitute(&LineRange::Default, r"/foo/\U&/", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "FOO");

        let mut doc = Document::from_text("foo", UndoKind::Linear);
        substitute(&LineRange::Default, r"/foo/\u&/", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "Foo");

        let mut doc = Document::from_text("foo bar", UndoKind::Linear);
        substitute(
            &LineRange::Default,
            r"/foo/\U&\E-x/",
            false,
            &mut st,
            &mut doc,
        )
        .unwrap();
        assert_eq!(doc.text(), "FOO-x bar");
    }

    #[test]
    fn tilde_reuses_the_previous_replacement() {
        let mut doc = Document::from_text("a b", UndoKind::Linear);
        let mut st = state();
        substitute(&LineRange::Default, "/a/x/", false, &mut st, &mut doc).unwrap();
        substitute(&LineRange::Default, "/b/~y/", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "x xy");
    }

    #[test]
    fn tilde_is_recorded_expanded_and_reinterprets_the_previous_source() {
        // Neovim: `:s/a/x&/`, `:s/b/~y/`, `:s/c/~/` on "a b c" gives
        // "xa xby xcy" — `~` inserts the previous replacement as source
        // (its `&` is this call's match), and what's recorded is the
        // expanded string, not a second literal `~`.
        let mut doc = Document::from_text("a b c", UndoKind::Linear);
        let mut st = state();
        for args in ["/a/x&/", "/b/~y/", "/c/~/"] {
            substitute(&LineRange::Default, args, false, &mut st, &mut doc).unwrap();
        }
        assert_eq!(doc.text(), "xa xby xcy");
        let (_, replacement, _) = st.last_substitution.clone().unwrap();
        assert_eq!(replacement, "x&y");
    }

    #[test]
    fn an_escaped_tilde_stays_a_literal_tilde() {
        let mut doc = Document::from_text("a b", UndoKind::Linear);
        let mut st = state();
        substitute(&LineRange::Default, "/a/x/", false, &mut st, &mut doc).unwrap();
        substitute(&LineRange::Default, "/b/\\~/", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "x ~");
    }

    #[test]
    fn ampersand_flag_with_no_previous_substitute_runs_with_no_flags() {
        // Neovim: `/a` then `g&` (`:%s//~/&`) with no `:s` yet deletes the
        // first `a` on every line, with no error.
        let mut doc = Document::from_text("a a\na a", UndoKind::Linear);
        let mut st = state();
        st.last_pattern = Some("a".to_string());
        let (range, _) = range::parse_range("%");
        substitute(&range, "//~/&", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), " a\n a");
    }

    #[test]
    fn empty_pattern_with_no_previous_search_is_e35_and_leaves_the_text() {
        let mut doc = Document::from_text("a", UndoKind::Linear);
        let mut st = state();
        match substitute(&LineRange::Default, "//~/&", false, &mut st, &mut doc) {
            Err(message) => assert!(message.contains("E35"), "{message}"),
            Ok(_) => panic!("expected E35 with no previous pattern"),
        }
        assert_eq!(doc.text(), "a");
    }

    #[test]
    fn a_zero_width_global_match_never_doubles_up_at_the_lines_end() {
        let mut doc = Document::from_text("abc", UndoKind::Linear);
        let mut st = state();
        substitute(&LineRange::Default, "/x*/-/g", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "-a-b-c");
    }

    #[test]
    fn the_cursor_lands_on_the_highest_substituted_line() {
        let mut doc = Document::from_text("a\na\na", UndoKind::Linear);
        let mut st = state();
        let (range, _) = range::parse_range("%");
        substitute(&range, "/a/b/", false, &mut st, &mut doc).unwrap();
        assert_eq!(st.current_line, 2);
    }

    #[test]
    fn a_literal_r_split_lands_the_cursor_on_the_new_second_line() {
        let mut doc = Document::from_text("abc", UndoKind::Linear);
        let mut st = state();
        substitute(&LineRange::Default, r"/b/\r/", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "a\nc");
        assert_eq!(st.current_line, 1);
    }

    #[test]
    fn a_global_literal_r_split_lands_the_cursor_on_the_lines_own_last_piece() {
        let mut doc = Document::from_text("a,b,c", UndoKind::Linear);
        let mut st = state();
        substitute(&LineRange::Default, r"/,/\r/g", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "a\nb\nc");
        assert_eq!(st.current_line, 2);
    }

    #[test]
    fn an_earlier_lines_split_shifts_a_later_matched_lines_final_cursor_down() {
        let mut doc = Document::from_text("a,a\nb,b", UndoKind::Linear);
        let mut st = state();
        let (range, _) = range::parse_range("%");
        // Line 0 splits into two lines by its own `\r`, pushing line 1's
        // own split further down the final buffer — the cursor has to
        // land on the highest matched line's *final* position (after
        // every earlier split has shifted it), not its pre-split index.
        substitute(&range, r"/,/\r/", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "a\na\nb\nb");
        assert_eq!(st.current_line, 3);
    }

    #[test]
    fn repeat_without_keep_flags_drops_the_previous_calls_own_flags() {
        let mut doc = Document::from_text("a a\na a", UndoKind::Linear);
        let mut st = state();
        substitute(&LineRange::Default, "/a/b/g", false, &mut st, &mut doc).unwrap();
        st.current_line = 1;
        let plan = SubstitutePlan::repeat("", false, &mut st).unwrap();
        apply_plan(&LineRange::Default, &plan, &mut st, &mut doc).unwrap();
        // No `g` carried over, so only the first `a` on line 1 changes.
        assert_eq!(doc.text(), "b b\nb a");
    }

    #[test]
    fn repeat_with_keep_flags_merges_in_the_previous_calls_own_flags() {
        let mut doc = Document::from_text("a a\na a", UndoKind::Linear);
        let mut st = state();
        substitute(&LineRange::Default, "/a/b/g", false, &mut st, &mut doc).unwrap();
        st.current_line = 1;
        let plan = SubstitutePlan::repeat("", true, &mut st).unwrap();
        apply_plan(&LineRange::Default, &plan, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "b b\nb b");
    }

    #[test]
    fn repeat_with_keep_flags_and_a_trailing_count_keeps_the_count_its_own_token() {
        let mut doc = Document::from_text("a\na\na\na", UndoKind::Linear);
        let mut st = state();
        substitute(&LineRange::Default, "/a/b/", false, &mut st, &mut doc).unwrap();
        let plan = SubstitutePlan::repeat(" 2", true, &mut st).unwrap();
        apply_plan(&LineRange::Default, &plan, &mut st, &mut doc).unwrap();
        // `[count]` restarts the range at the cursor's line (still line 0,
        // where the first `:s` landed it) and runs 2 lines from there —
        // line 0 was already changed, so only line 1 matches again.
        assert_eq!(doc.text(), "b\nb\na\na");
        assert_eq!(st.current_line, 1);
    }

    #[test]
    fn repeat_with_no_previous_substitute_is_an_error() {
        let mut st = state();
        match SubstitutePlan::repeat("", true, &mut st) {
            Err(message) => assert!(message.contains("E33")),
            Ok(_) => panic!("expected E33 with no previous substitute"),
        }
    }
}
