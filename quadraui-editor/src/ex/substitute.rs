//! `:s` / `:substitute` — search-and-replace over a range, built on
//! `quadraui-vim`'s `vim_regex` pattern translator.

use quadraui_text::{Edit, Effect, Pos, Range};
use quadraui_vim::vim_regex::{self, Captures, Compiled};

use crate::document::Document;

use super::command;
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

    // The highest-numbered line this call matched, and the extra lines
    // its own replacement split it into (a literal `\r` in `replacement`
    // inserts a newline, same as `\n` in a fresh `Edit::insert` — see
    // [`expand_replacement`]). Tracked together since the cursor lands on
    // *that* line's own last resulting line, not just its original index.
    let mut last_matched: Option<(usize, usize)> = None;
    // Descending so a replacement that inserts a literal newline (`\r`)
    // and splits a line in two never shifts a not-yet-processed line's
    // index — every line this loop still has to visit sits above the one
    // just edited.
    for line in (start..=end).rev() {
        let Some(text) = doc.line(line) else {
            continue;
        };
        let text = text.into_owned();
        let Some(new_text) = plan.apply(&text) else {
            continue;
        };
        // The loop runs in descending order, but vim leaves the cursor on
        // the *highest* substituted line — track the max seen regardless
        // of visit order rather than just the last one.
        let split_lines = new_text.matches('\n').count();
        last_matched = Some(match last_matched {
            Some((prev, prev_split)) if prev > line => (prev, prev_split),
            _ => (line, split_lines),
        });
        let old_len = text.chars().count();
        doc.apply(Edit::delete(Range::new(
            Pos::new(line, 0),
            Pos::new(line, old_len),
        )))
        .map_err(|e| e.to_string())?;
        doc.apply(Edit::insert(Pos::new(line, 0), new_text))
            .map_err(|e| e.to_string())?;
    }

    let mut effects = match last_matched {
        Some((line, split_lines)) => {
            state.current_line = (line + split_lines).min(doc.line_count().saturating_sub(1));
            Vec::new()
        }
        None => plan.not_found(),
    };
    // `:s/a/x/|s/b/y/` — vim's "see `|` as part of their argument" rule
    // (`:h :bar`) doesn't apply to `:s`: once its own `/pattern/replacement/
    // [flags] [count]` grammar is fully consumed, anything left starting
    // with an unescaped `|` is the next ex command on this same line,
    // running with no range of its own (defaulting to whatever line this
    // call's own cursor move just landed on).
    if let Some(continuation) = plan.continuation {
        effects.extend(command::execute_inner(&continuation, doc, state)?);
    }
    Ok(effects)
}

/// One `:s` call's arguments, parsed and compiled, independent of what
/// the substitution runs over — a [`Document`]'s lines ([`substitute`])
/// or a host domain's cells ([`super::domain`]). Parsing also records the
/// call in [`ExState::last_pattern`]/[`ExState::last_substitution`], the
/// same as vim does before touching any text.
pub(super) struct SubstitutePlan {
    compiled: Compiled,
    pattern: String,
    replacement: String,
    /// The previous call's replacement, which `~` expands to.
    previous_replacement: Option<String>,
    global: bool,
    no_error: bool,
    /// The `n` flag: report the match count instead of substituting.
    pub count_only: bool,
    /// The trailing `[count]`, if given.
    pub count: Option<usize>,
    /// Whatever follows an unescaped `|` after this call's own flags/count
    /// — the next ex command chained onto this one (`:s/a/x/|s/b/y/`).
    /// `None` when there's nothing past this call's own grammar, or the
    /// delimiter this call's own pattern used was itself `|` (so there's
    /// no bar left over to mean anything else).
    pub(super) continuation: Option<String>,
}

impl SubstitutePlan {
    pub(super) fn parse(args: &str, state: &mut ExState) -> Result<Self, String> {
        let trimmed = args.trim_start();
        // A leading `&` is also "bare" — `:&`/`:&&` (`super::command`'s
        // `Verb::RepeatSubstitute`) spell "reuse the previous pattern and
        // replacement" by handing this a flags string starting with `&`,
        // the same flag letter [`parse_flags_and_count`]'s own `&`
        // already merges in the previous call's flags. The cost is that
        // `&` itself can no longer be this call's own delimiter (`:s&a&b&`)
        // — vim allows it, but nothing in this crate's own corpus does,
        // and the ambiguity with `:&`'s bare form is otherwise
        // unresolvable from the text alone.
        let starts_bare = trimmed
            .chars()
            .next()
            .map(|c| c.is_alphanumeric() || c == '&')
            .unwrap_or(true);

        let (pattern, replacement, flags_and_count, delim) = if starts_bare {
            let (pattern, replacement, _) = state
                .last_substitution
                .clone()
                .ok_or_else(|| "E33: No previous substitute regular expression".to_string())?;
            (pattern, replacement, trimmed.to_string(), None)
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
            (pattern, replacement, flags_and_count, Some(delim))
        };

        let (flags_and_count, continuation) = split_trailing_bar(&flags_and_count, delim);
        let (letters, count) = parse_flags_and_count(&flags_and_count, state)?;
        validate_flags(&letters)?;

        // Captured before it's overwritten below — `~` in this call's own
        // `replacement` expands to the *previous* call's replacement string.
        let previous_replacement = state.last_substitution.as_ref().map(|(_, r, _)| r.clone());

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
            previous_replacement,
            global: letters.contains('g'),
            no_error: letters.contains('e'),
            count_only: letters.contains('n'),
            count,
            continuation,
        })
    }

    /// `text` with this call's substitution applied, or `None` if the
    /// pattern never matched it.
    pub(super) fn apply(&self, text: &str) -> Option<String> {
        apply_substitution(
            &self.compiled,
            text,
            &self.replacement,
            self.global,
            self.previous_replacement.as_deref(),
        )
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
        let (_, _, prev_flags) = state
            .last_substitution
            .as_ref()
            .ok_or_else(|| "E35: No previous substitute flags".to_string())?;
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
    previous: Option<&str>,
) -> Option<String> {
    let mut out = String::new();
    let mut tail = 0usize;
    let mut pos = 0usize;
    let mut matched = false;
    while let Some(caps) = compiled.captures_at(text, pos) {
        let (mstart, mend) = compiled.span(&caps);
        out.push_str(&text[tail..mstart]);
        out.push_str(&expand_replacement(replacement, &caps, compiled, previous));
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
/// them. `~` expands to `previous` (the last `:s` call's own replacement
/// string, literally — vim's own "repeat the previous replacement"
/// shorthand); `None` when there's no previous call to reuse, same as a
/// pattern with nothing to match.
fn expand_replacement(
    replacement: &str,
    caps: &Captures,
    compiled: &Compiled,
    previous: Option<&str>,
) -> String {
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
        if c == '~' {
            if let Some(prev) = previous {
                push_cased(&mut out, prev, mode, &mut one_shot);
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

/// Splits `s` at the first unescaped `|`, for a chained ex command
/// (`:s/a/x/|s/b/y/`'s trailing `|s/b/y/`) — `None` for the second part
/// when there's no such `|`, or when `delim` is itself `|` (this call's
/// own pattern already claimed every `|` as its own delimiter, so none is
/// left over to mean "next command").
fn split_trailing_bar(s: &str, delim: Option<char>) -> (String, Option<String>) {
    if delim == Some('|') {
        return (s.to_string(), None);
    }
    let mut chars = s.char_indices();
    while let Some((i, c)) = chars.next() {
        if c == '\\' {
            chars.next();
            continue;
        }
        if c == '|' {
            return (s[..i].to_string(), Some(s[i + 1..].to_string()));
        }
    }
    (s.to_string(), None)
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
        assert!(effects.is_empty());
        assert_eq!(doc.text(), "bar foo");
    }

    #[test]
    fn g_flag_replaces_every_match_on_the_line() {
        let mut doc = Document::from_text("foo foo foo", UndoKind::Linear);
        let mut st = state();
        substitute(&LineRange::Default, "/foo/bar/g", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "bar bar bar");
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
    fn tilde_reuses_the_previous_replacement_literally() {
        let mut doc = Document::from_text("a b", UndoKind::Linear);
        let mut st = state();
        substitute(&LineRange::Default, "/a/x/", false, &mut st, &mut doc).unwrap();
        substitute(&LineRange::Default, "/b/~y/", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "x xy");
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
}
