//! `:s` / `:substitute` — search-and-replace over a range, built on
//! `quadraui-vim`'s `vim_regex` pattern translator.

use quadraui_text::{Edit, Effect, Pos, Range};
use quadraui_vim::vim_regex::{self, Captures, Compiled};

use crate::document::Document;

use super::range::{self, LineRange};
use super::ExState;

/// `:s[ubstitute][!]/pattern/replacement/[flags]`.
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
    let trimmed = args.trim_start();
    let starts_bare = trimmed
        .chars()
        .next()
        .map(|c| c.is_alphanumeric())
        .unwrap_or(true);

    let (pattern, replacement, flags) = if starts_bare {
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
        let flags = parts.get(2).cloned().unwrap_or_default();
        (pattern, replacement, flags)
    };

    state.last_pattern = Some(pattern.clone());
    state.last_substitution = Some((pattern.clone(), replacement.clone(), flags.clone()));

    let global = flags.contains('g');
    let ignorecase = flags.contains('i') && !flags.contains('I');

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

    let (start, end) =
        range::resolve_range(range, (state.current_line, state.current_line), state, doc)?;

    let mut last_matched = None;
    // Descending so a replacement that inserts a literal newline (`\r`)
    // and splits a line in two never shifts a not-yet-processed line's
    // index — every line this loop still has to visit sits above the one
    // just edited.
    for line in (start..=end).rev() {
        let Some(text) = doc.line(line) else {
            continue;
        };
        let text = text.into_owned();
        let Some(new_text) = apply_substitution(&compiled, &text, &replacement, global) else {
            continue;
        };
        last_matched = Some(line);
        let old_len = text.chars().count();
        doc.apply(Edit::delete(Range::new(
            Pos::new(line, 0),
            Pos::new(line, old_len),
        )))
        .map_err(|e| e.to_string())?;
        doc.apply(Edit::insert(Pos::new(line, 0), new_text))
            .map_err(|e| e.to_string())?;
    }

    match last_matched {
        Some(line) => {
            state.current_line = line.min(doc.line_count().saturating_sub(1));
            Ok(Vec::new())
        }
        None => Ok(vec![Effect::Message(format!(
            "E486: Pattern not found: {pattern}"
        ))]),
    }
}

/// Replaces every match (or just the first, unless `global`) of `compiled`
/// in `text` with `replacement`, expanded per match. `None` if `compiled`
/// never matched at all.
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
        pos = if mend > pos { mend } else { pos + 1 };
        if pos > text.len() {
            break;
        }
        while pos < text.len() && !text.is_char_boundary(pos) {
            pos += 1;
        }
    }
    if !matched {
        return None;
    }
    out.push_str(&text[tail..]);
    Some(out)
}

/// Expands `&`, `\0`..`\9`, `\r`, `\n`, `\t`, `\&`, `\\` in a `:s`
/// replacement string against one match's captures. `\1`..`\9` go through
/// [`Compiled::group_map`] since `\zs`/`\ze` can inject a group ahead of
/// the pattern's own, renumbering them.
fn expand_replacement(replacement: &str, caps: &Captures, compiled: &Compiled) -> String {
    let mut out = String::new();
    let mut chars = replacement.chars();
    while let Some(c) = chars.next() {
        if c == '&' {
            if let Some(m) = caps.get(0) {
                out.push_str(m.as_str());
            }
            continue;
        }
        if c != '\\' {
            out.push(c);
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
                    out.push_str(m.as_str());
                }
            }
            Some('r') => out.push('\n'),
            Some('n') => out.push('\0'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => out.push('\\'),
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
}
