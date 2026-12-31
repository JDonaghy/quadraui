//! `gq`/`gw` (`:h gq`, `:h gw`): reflow a linewise range of text to
//! `'textwidth'` ([`HostContext::textwidth`]).
//!
//! Every motion, text object, doubled (`gqq`/`gqgq`/`gww`/`gwgw`) and
//! Visual (`Vgq`) form reaches this module through
//! [`crate::operator::apply_linewise`] — [`crate::operator::Op::Format`] is
//! always linewise, so a charwise motion (`gqw`) formats every line it
//! touches, as in Vim.
//!
//! The range splits into paragraphs at blank lines, which stay as they
//! are. Each paragraph is joined the way `J` joins lines (one space
//! between lines, two after a sentence end under `'joinspaces'`, none
//! before a `)`), keeping whitespace inside a line, and then broken
//! greedily at whitespace so every line fits in `'textwidth'` display
//! cells; a word wider than that sits on a line of its own. Each line the
//! paragraph wraps onto starts with the indent `'autoindent'`
//! ([`HostContext::resolve_autoindent`]) derives from its first line.
//!
//! `gq` leaves the cursor on the first non-blank of the last formatted
//! line; `gw` puts it back where it was, clamped into the reflowed text.

use quadraui_text::{Edit, Effect, Pos, Range, TextBuffer};

use crate::engine::{HostContext, VimEngine};
use crate::motion;
use crate::operator;

/// The width `gq` breaks lines at: `'textwidth'`, or (when it is `0`) the
/// window width less one, capped at 79 — Vim's own fallback
/// (`:h 'textwidth'`).
pub(crate) fn effective_textwidth(ctx: &HostContext) -> usize {
    if ctx.textwidth > 0 {
        ctx.textwidth
    } else {
        ctx.window_width.saturating_sub(1).clamp(1, 79)
    }
}

/// Reflows lines `start_line..=end_line` of `buf` as one undo step.
/// `keep_cursor` is `gw`'s cursor rule; `false` is `gq`'s.
pub(crate) fn format_lines<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    start_line: usize,
    end_line: usize,
    keep_cursor: bool,
) -> Vec<Effect> {
    let last = buf.line_count().saturating_sub(1);
    let end_line = end_line.min(last);
    if start_line > end_line {
        return Vec::new();
    }
    let saved = engine.primary_pos();
    let width = effective_textwidth(ctx);
    let lines: Vec<String> = (start_line..=end_line)
        .map(|l| buf.line(l).map(|t| t.into_owned()).unwrap_or_default())
        .collect();
    let formatted = reflow(ctx, &lines, width);

    let mut effects = vec![Effect::UndoGroupBegin];
    if formatted != lines {
        let range = Range::new(
            Pos::new(start_line, 0),
            Pos::new(end_line, buf.line_len(end_line)),
        );
        if buf.apply(Edit::delete(range)).is_ok() {
            let _ = buf.apply(Edit::insert(Pos::new(start_line, 0), formatted.join("\n")));
        }
    }
    effects.push(Effect::UndoGroupEnd);

    engine.curswant = None;
    let new_end = start_line + formatted.len().saturating_sub(1);
    let cursor = if keep_cursor {
        let line = saved.line.min(buf.line_count().saturating_sub(1));
        operator::clamp_cursor_col(buf, Pos::new(line, saved.col))
    } else {
        Pos::new(
            new_end,
            first_non_blank(&buf.line(new_end).unwrap_or_default()),
        )
    };
    engine.set_primary_cursor(cursor);
    effects
}

/// Column of `line`'s first non-blank character (its last character when
/// it is all blank, `0` when empty).
fn first_non_blank(line: &str) -> usize {
    let chars: Vec<char> = line.chars().collect();
    chars
        .iter()
        .position(|&c| !motion::is_white(c))
        .unwrap_or(chars.len().saturating_sub(1))
}

fn is_blank(line: &str) -> bool {
    line.chars().all(motion::is_white)
}

/// `lines` reflowed to `width` display cells, paragraph by paragraph.
fn reflow(ctx: &HostContext, lines: &[String], width: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if is_blank(&lines[i]) {
            out.push(lines[i].clone());
            i += 1;
            continue;
        }
        let start = i;
        while i < lines.len() && !is_blank(&lines[i]) {
            i += 1;
        }
        out.extend(reflow_paragraph(ctx, &lines[start..i], width));
    }
    out
}

/// One word of a paragraph and the whitespace that separates it from the
/// word before it (empty for the paragraph's first word).
struct Token {
    gap: String,
    word: String,
}

/// The words of a non-blank `para`, joined across its lines with `J`'s
/// spacing rule ([`join_gap`]) and keeping each line's own internal
/// whitespace.
fn tokens(ctx: &HostContext, para: &[String]) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::new();
    for line in para {
        let line = line.trim_matches(motion::is_white);
        let mut gap = String::new();
        let mut word = String::new();
        let mut first_on_line = true;
        let mut push = |gap: &mut String, word: &mut String, first: &mut bool| {
            let gap = if *first {
                match out.last() {
                    Some(prev) => join_gap(ctx, &prev.word, word),
                    None => String::new(),
                }
            } else {
                std::mem::take(gap)
            };
            out.push(Token {
                gap,
                word: std::mem::take(word),
            });
            *first = false;
        };
        for c in line.chars() {
            if motion::is_white(c) {
                if !word.is_empty() {
                    push(&mut gap, &mut word, &mut first_on_line);
                }
                gap.push(c);
            } else {
                word.push(c);
            }
        }
        if !word.is_empty() {
            push(&mut gap, &mut word, &mut first_on_line);
        }
    }
    out
}

/// The whitespace `J` puts between `prev` (the end of one line) and
/// `next` (the start of the following one).
fn join_gap(ctx: &HostContext, prev: &str, next: &str) -> String {
    if next.starts_with(')') {
        String::new()
    } else if ctx.joinspaces && prev.ends_with(['.', '!', '?']) {
        "  ".to_string()
    } else {
        " ".to_string()
    }
}

/// Display cells `text` occupies starting at display column `vcol`.
fn text_width(ctx: &HostContext, text: &str, vcol: usize) -> usize {
    let mut col = vcol;
    for c in text.chars() {
        col += motion::cells(ctx, c, col);
    }
    col - vcol
}

fn reflow_paragraph(ctx: &HostContext, para: &[String], width: usize) -> Vec<String> {
    let first = &para[0];
    let first_indent: String = first.chars().take_while(|&c| motion::is_white(c)).collect();
    let wrap_indent = ctx.resolve_autoindent(first).unwrap_or_default();
    let mut out = Vec::new();
    let mut cur = first_indent;
    let mut cur_has_word = false;
    for tok in tokens(ctx, para) {
        if cur_has_word {
            let cur_w = text_width(ctx, &cur, 0);
            let add = text_width(ctx, &tok.gap, cur_w);
            let add = add + text_width(ctx, &tok.word, cur_w + add);
            if cur_w + add <= width {
                cur.push_str(&tok.gap);
                cur.push_str(&tok.word);
                continue;
            }
            out.push(std::mem::replace(&mut cur, wrap_indent.clone()));
        }
        cur.push_str(&tok.word);
        cur_has_word = true;
    }
    out.push(cur);
    out
}
