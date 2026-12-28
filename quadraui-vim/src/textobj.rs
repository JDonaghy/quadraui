//! Text-object range functions (`iw`, `ap`, `i(`, `a"`, `it`, …) as pure
//! functions over a [`TextBuffer`], a cursor [`Pos`] and a count —
//! callable without [`VimEngine`](crate::VimEngine)'s operator grammar.
//!
//! Each ports Vim's own `textobject.c` routine (`current_word`,
//! `current_sent`, `current_par`, `current_block`, `current_quote`,
//! `current_tagblock`) for the non-Visual case — what an operator such as
//! `d`/`c`/`y` applies the object to. A function returns `None` exactly
//! where Vim's routine fails (and the pending operator is cancelled): too
//! large a count, no enclosing bracket/quote/tag, and so on. `None` is
//! also [`crate::engine::VimEngine::command_failed`]'s own signal: every
//! caller ([`crate::operator_textobj::handle_operator_textobj`],
//! [`crate::visual`]'s own text-object handling) sets the flag right
//! there, the same way a failing motion or search does, so a macro
//! replaying `di(` against text with no enclosing parens aborts instead
//! of running its later keys as if the delete had happened.

use quadraui_text::{Pos, Range, TextBuffer};

use crate::engine::HostContext;
use crate::motion::{
    cls, end_word, find_match, findsent, fwd_word, is_white, starts_para, Keyword, Text,
};

/// The span a text object selects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextObject {
    /// The selected text, end-exclusive. For a [`linewise`](Self::linewise)
    /// object it runs from column 0 of the first line to the end of the
    /// last line (excluding that line's newline); an operator applying it
    /// line-wise takes the whole lines.
    ///
    /// A charwise range whose end is column 0 of a later line includes the
    /// newline before it — the raw Vim "exclusive" motion result, before
    /// `:h exclusive-linewise`'s operator adjustment, which is the caller's
    /// to apply.
    pub range: Range,
    /// Whether the object is line-wise (`ip`/`ap`) rather than charwise.
    pub linewise: bool,
}

impl TextObject {
    fn charwise(start: Pos, end: Pos) -> Self {
        Self {
            range: Range::new(start, end),
            linewise: false,
        }
    }
}

/// The text object named by `obj` (the key after `i`/`a`: `w`, `W`, `s`,
/// `p`, `(`/`)`/`b`, `{`/`}`/`B`, `[`/`]`, `<`/`>`, `"`, `'`, `` ` ``, `t`),
/// `inner` for the `i` variant and `around` for `a`. `None` for an unknown
/// object or wherever Vim's own object fails.
pub fn select<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    pos: Pos,
    count: usize,
    around: bool,
    obj: char,
) -> Option<TextObject> {
    match obj {
        'w' => word(buf, ctx, pos, count, around, false),
        'W' => word(buf, ctx, pos, count, around, true),
        's' => sentence(buf, pos, count, around),
        'p' => paragraph(buf, pos, count, around),
        '(' | ')' | 'b' => block(buf, pos, count, around, '(', ')'),
        '{' | '}' | 'B' => block(buf, pos, count, around, '{', '}'),
        '[' | ']' => block(buf, pos, count, around, '[', ']'),
        '<' | '>' => block(buf, pos, count, around, '<', '>'),
        '"' | '\'' | '`' => quote(buf, pos, count, around, obj),
        't' => tag(buf, pos, count, around),
        _ => None,
    }
}

/// The exclusive end for an inclusive end position `p`: one character
/// past it, or `p` itself on a NUL (an inclusive end there never takes the
/// newline).
fn after<B: TextBuffer + ?Sized>(t: &Text<'_, B>, p: Pos) -> Pos {
    if p.col < t.line_len(p.line) {
        Pos::new(p.line, p.col + 1)
    } else {
        p
    }
}

/// Vim's `back_in_line()`: back to the start of the run of `pos`'s class
/// on its line.
fn back_in_line<B: TextBuffer + ?Sized>(
    t: &Text<'_, B>,
    kw: &Keyword,
    mut pos: Pos,
    big: bool,
) -> Pos {
    let sclass = cls(t, kw, pos, big);
    while pos.col > 0 && cls(t, kw, Pos::new(pos.line, pos.col - 1), big) == sclass {
        pos.col -= 1;
    }
    pos
}

/// `iw`/`aw` (`big == false`) and `iW`/`aW`.
///
/// `iw` is `count` runs of one class (word, punctuation or blanks); `aw`
/// is `count` words with the white space after each — or, when the last
/// word has none after it, the white space before the first (but never
/// the indent at the start of a line).
pub fn word<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    pos: Pos,
    count: usize,
    around: bool,
    big: bool,
) -> Option<TextObject> {
    let t = Text::new(buf);
    let kw = Keyword::parse(&ctx.iskeyword);
    let class = |p: Pos| cls(&t, &kw, p, big);
    let mut count = count.max(1);

    let start_pos = back_in_line(&t, &kw, t.clamp(pos), big);
    let mut cur = start_pos;
    let mut include_white = false;
    let mut inclusive = true;
    if (class(cur) == 0) == around {
        let (p, ok) = end_word(&t, &kw, cur, 1, big, true, true);
        if !ok {
            return None;
        }
        cur = p;
    } else {
        cur = fwd_word(&t, &kw, cur, 1, big, true).0;
        if cur.col == 0 {
            t.decl(&mut cur);
        } else {
            cur.col -= 1;
        }
        include_white = around;
    }
    count -= 1;

    while count > 0 {
        inclusive = true;
        if t.incl(&mut cur) == -1 {
            return None;
        }
        if around != (class(cur) == 0) {
            let (p, ok) = fwd_word(&t, &kw, cur, 1, big, true);
            if !ok && count > 1 {
                return None;
            }
            cur = p;
            if cur.col == 0 {
                inclusive = false;
            } else {
                cur.col -= 1;
            }
        } else {
            let (p, ok) = end_word(&t, &kw, cur, 1, big, true, true);
            if !ok {
                return None;
            }
            cur = p;
        }
        count -= 1;
    }

    let mut start = start_pos;
    if include_white && (class(cur) != 0 || (cur.col == 0 && !inclusive)) && start_pos.col > 0 {
        // No white space after the words: take the white space before
        // them instead, unless it is the line's indent.
        let before = back_in_line(&t, &kw, Pos::new(start_pos.line, start_pos.col - 1), big);
        if class(before) == 0 && before.col > 0 {
            start = before;
        }
    }
    let end = if inclusive { after(&t, cur) } else { cur };
    Some(TextObject::charwise(start, end))
}

/// Vim's `find_first_blank()`: back over the white space before `pos`.
fn find_first_blank<B: TextBuffer + ?Sized>(t: &Text<'_, B>, pos: &mut Pos) {
    while t.decl(pos) != -1 {
        if !t.char_at(*pos).is_some_and(is_white) {
            t.incl(pos);
            break;
        }
    }
}

/// Vim's `findsent_forward()`.
fn findsent_forward<B: TextBuffer + ?Sized>(
    t: &Text<'_, B>,
    pos: &mut Pos,
    count: usize,
    mut at_start_sent: bool,
) {
    for remaining in (0..count).rev() {
        if let Some(p) = findsent(t, *pos, true, 1) {
            *pos = p;
        }
        if at_start_sent {
            find_first_blank(t, pos);
        }
        if remaining == 0 || at_start_sent {
            t.decl(pos);
        }
        at_start_sent = !at_start_sent;
    }
}

/// `is`/`as`: `count` sentences (see [`crate::motion::sentence`] for what
/// ends one). On the white space between two sentences, `is` counts that
/// white space as one of the `count` objects; `as` takes the white space
/// after the sentence, or before it when there is none after.
pub fn sentence<B: TextBuffer + ?Sized>(
    buf: &B,
    pos: Pos,
    count: usize,
    around: bool,
) -> Option<TextObject> {
    let t = Text::new(buf);
    let count = count.max(1);
    let origin = t.clamp(pos);
    let mut cursor = findsent(&t, origin, true, 1).unwrap_or(origin);

    // Did the cursor start on the blanks just before the next sentence?
    let mut p = origin;
    while t.char_at(p).is_some_and(is_white) {
        if t.incl(&mut p) == -1 {
            break;
        }
    }
    let start_blank = p == cursor;
    let mut start_pos = origin;
    if start_blank {
        find_first_blank(&t, &mut start_pos);
    } else {
        cursor = findsent(&t, cursor, false, 1).unwrap_or(cursor);
        start_pos = cursor;
    }

    let ncount = if around {
        count * 2
    } else {
        count - usize::from(start_blank)
    };
    if ncount > 0 {
        findsent_forward(&t, &mut cursor, ncount, true);
    } else {
        t.decl(&mut cursor);
    }

    if around {
        if start_blank {
            find_first_blank(&t, &mut cursor);
            if t.char_at(cursor).is_some_and(is_white) {
                t.decl(&mut cursor);
            }
        } else if !t.char_at(cursor).is_some_and(is_white) {
            find_first_blank(&t, &mut start_pos);
        }
    }

    // Take the newline after the sentence too, if there is one.
    let mut end = cursor;
    let end = if t.incl(&mut end) == -1 {
        after(&t, end)
    } else {
        end
    };
    Some(TextObject::charwise(start_pos, end))
}

/// `ip`/`ap`, line-wise. A paragraph here is a run of non-blank lines, and
/// a line of only spaces/tabs counts as blank (unlike `}`). `ip` takes
/// `count` alternating paragraph/blank runs starting with the cursor's;
/// `ap` takes `count` paragraphs each with the blank lines after it — or,
/// when the last has none after it, the blank lines before the first.
pub fn paragraph<B: TextBuffer + ?Sized>(
    buf: &B,
    pos: Pos,
    count: usize,
    around: bool,
) -> Option<TextObject> {
    let t = Text::new(buf);
    let last = t.last_line();
    let white = |l: usize| t.is_white_line(l);
    let mut start = pos.line.min(last);

    let white_in_front = white(start);
    while start > 0 {
        if white_in_front {
            if !white(start - 1) {
                break;
            }
        } else if white(start - 1) || starts_para(&t, start) {
            break;
        }
        start -= 1;
    }

    // Past the end of any white lines; `end` is one past the last line so
    // far (Vim's `end_lnum` before its decrement).
    let mut end = start;
    while end <= last && white(end) {
        end += 1;
    }
    let mut end = end as isize - 1;

    let mut i = count.max(1);
    if !around && white_in_front {
        i -= 1;
    }
    let last_i = last as isize;
    while i > 0 {
        i -= 1;
        if end == last_i {
            return None;
        }
        let do_white = !around && white((end + 1) as usize);
        if around || !do_white {
            end += 1;
            while end < last_i && !white((end + 1) as usize) && !starts_para(&t, (end + 1) as usize)
            {
                end += 1;
            }
        }
        if i == 0 && white_in_front && around {
            break;
        }
        if around || do_white {
            while end < last_i && white((end + 1) as usize) {
                end += 1;
            }
        }
    }
    let end = end.max(start as isize) as usize;

    if !white_in_front && !white(end) && around {
        while start > 0 && white(start - 1) {
            start -= 1;
        }
    }

    Some(TextObject {
        range: Range::new(Pos::new(start, 0), Pos::new(end, t.line_len(end))),
        linewise: true,
    })
}

/// Whether `pos` is within its line's leading white space — Vim's
/// `inindent(1)`.
fn in_indent<B: TextBuffer + ?Sized>(t: &Text<'_, B>, pos: Pos) -> bool {
    t.with_line(pos.line, |l| {
        l.iter().take_while(|&&c| is_white(c)).count() > pos.col
    })
}

/// `i(`/`a(` and the other bracket blocks, `open`/`close` naming the pair.
///
/// `count` selects the `count`-th enclosing block. When the cursor is in
/// no block, the next block after it is used (Vim's forward fallback).
/// `i(` leaves out the brackets, and also the line break after an opening
/// bracket that ends its line and the indent before a closing bracket that
/// starts its line, so `di{` on a multi-line block keeps `{` and `}` on
/// their own lines.
pub fn block<B: TextBuffer + ?Sized>(
    buf: &B,
    pos: Pos,
    count: usize,
    around: bool,
    open: char,
    close: char,
) -> Option<TextObject> {
    let t = Text::new(buf);
    let mut cur = t.clamp(pos);
    if open == '{' {
        while in_indent(&t, cur) {
            if t.inc(&mut cur) != 0 {
                break;
            }
        }
    }
    if t.char_at(cur) == Some(open) {
        cur.col += 1;
    }

    let backward = find_match(&t, cur, close, open, true, false, false).is_some();
    let mut start_pos = cur;
    for _ in 0..count.max(1) {
        let found = if backward {
            find_match(&t, start_pos, close, open, true, false, false)
        } else {
            find_match(&t, start_pos, close, open, false, false, false)
        };
        start_pos = found?;
    }
    let mut cur = find_match(&t, start_pos, open, close, false, false, false)?;

    let mut sol = false;
    if !around {
        t.incl(&mut start_pos);
        sol = cur.col == 0;
        t.decl(&mut cur);
        while in_indent(&t, cur) {
            sol = true;
            if t.decl(&mut cur) != 0 {
                break;
            }
        }
    }

    let end = if sol {
        t.incl(&mut cur);
        cur
    } else if start_pos <= cur {
        after(&t, cur)
    } else {
        start_pos
    };
    Some(TextObject::charwise(start_pos, end))
}

/// Vim's `find_next_quote()`: the next `quote` at or after `col`, skipping
/// a backslash-escaped character when `escape` is set.
fn find_next_quote(line: &[char], mut col: usize, quote: char, escape: bool) -> Option<usize> {
    loop {
        let c = *line.get(col)?;
        if escape && c == '\\' {
            col += 1;
            line.get(col)?;
        } else if c == quote {
            return Some(col);
        }
        col += 1;
    }
}

/// Vim's `find_prev_quote()`: the nearest unescaped `quote` before `col`,
/// or column 0 when there is none.
fn find_prev_quote(line: &[char], mut col: usize, quote: char) -> usize {
    while col > 0 {
        col -= 1;
        let n = line[..col].iter().rev().take_while(|&&c| c == '\\').count();
        if n % 2 == 1 {
            col -= n;
        } else if line[col] == quote {
            break;
        }
    }
    col
}

/// `i"`/`a"`, `i'`/`a'`, `` i` ``/`` a` ``, within the cursor's line.
///
/// On a quote character, quotes pair up from the start of the line to
/// decide whether it opens or closes a string; elsewhere the nearest quote
/// before the cursor opens it (or the first after, if there is none before
/// it). `a"` adds the white space after the closing quote, or before the
/// opening one when there is none after. A count of 2 or more makes `i"`
/// include the quotes.
pub fn quote<B: TextBuffer + ?Sized>(
    buf: &B,
    pos: Pos,
    count: usize,
    around: bool,
    quote: char,
) -> Option<TextObject> {
    let t = Text::new(buf);
    let pos = t.clamp(pos);
    let line: Vec<char> = t.with_line(pos.line, <[char]>::to_vec);
    let first_col = pos.col;

    let (mut col_start, mut col_end) = if line.get(first_col) == Some(&quote) {
        let mut cs = 0;
        loop {
            cs = find_next_quote(&line, cs, quote, false)?;
            if cs > first_col {
                return None;
            }
            let ce = find_next_quote(&line, cs + 1, quote, true)?;
            if first_col <= ce {
                break (cs, ce);
            }
            cs = ce + 1;
        }
    } else {
        let mut cs = find_prev_quote(&line, first_col, quote);
        if line.get(cs) != Some(&quote) {
            cs = find_next_quote(&line, cs, quote, false)?;
        }
        let ce = find_next_quote(&line, cs + 1, quote, true)?;
        (cs, ce)
    };

    if around {
        if line.get(col_end + 1).is_some_and(|&c| is_white(c)) {
            while line.get(col_end + 1).is_some_and(|&c| is_white(c)) {
                col_end += 1;
            }
        } else {
            while col_start > 0 && is_white(line[col_start - 1]) {
                col_start -= 1;
            }
        }
    }

    let include_quotes = around || count > 1;
    let start = if include_quotes {
        col_start
    } else {
        col_start + 1
    };
    let end = if include_quotes { col_end + 1 } else { col_end };
    Some(TextObject::charwise(
        Pos::new(pos.line, start),
        Pos::new(pos.line, end),
    ))
}

/// The character at `pos`, treating a line's NUL position (one past its
/// last character, where [`Text::char_at`] reads `None`) as the `\n` that
/// joins it to the next line — except on the last line, where there is no
/// next line to join to and it reads as `\0` instead, the same sentinel
/// [`Text::char_at`]'s own callers already treat as "nothing here".
/// Lets the tag scanner below walk the buffer as a single `char` stream,
/// matching tags across line breaks, without ever flattening the whole
/// buffer into one `Vec<char>` the way building that stream eagerly would.
fn flat_char<B: TextBuffer + ?Sized>(t: &Text<'_, B>, pos: Pos) -> char {
    t.char_at(pos)
        .unwrap_or(if pos.line < t.last_line() { '\n' } else { '\0' })
}

/// One step forward in the flattened stream [`flat_char`] reads, or `None`
/// at the very end of the buffer.
fn flat_next<B: TextBuffer + ?Sized>(t: &Text<'_, B>, pos: Pos) -> Option<Pos> {
    let mut p = pos;
    (t.inc(&mut p) != -1).then_some(p)
}

/// One step backward in the flattened stream [`flat_char`] reads, or
/// `None` at the very start of the buffer.
fn flat_prev<B: TextBuffer + ?Sized>(t: &Text<'_, B>, pos: Pos) -> Option<Pos> {
    let mut p = pos;
    (t.dec(&mut p) != -1).then_some(p)
}

/// Parses an HTML/XML tag starting at `start` (a `<`), returning its
/// lower-cased name, whether it is a closing tag, whether it is
/// self-closing, and the position just past its `>`. `None` for a
/// comment, doctype, processing instruction or malformed tag. Reads only
/// as far into the buffer as the tag itself runs, through [`flat_char`]/
/// [`flat_next`], never the whole document.
fn parse_tag<B: TextBuffer + ?Sized>(
    t: &Text<'_, B>,
    start: Pos,
) -> Option<(String, bool, bool, Pos)> {
    if flat_char(t, start) != '<' {
        return None;
    }
    let mut pos = flat_next(t, start)?;
    let closing = flat_char(t, pos) == '/';
    if closing {
        pos = flat_next(t, pos)?;
    }
    let first = flat_char(t, pos);
    if !first.is_ascii_alphabetic() && first != '_' {
        return None;
    }
    let mut name = String::new();
    loop {
        let c = flat_char(t, pos);
        if !(c.is_alphanumeric() || matches!(c, '-' | '_' | ':' | '.')) {
            break;
        }
        name.push(c);
        pos = flat_next(t, pos)?;
    }
    let name = name.to_ascii_lowercase();
    let mut in_quote = None;
    let mut prev_was_slash = false;
    loop {
        let c = flat_char(t, pos);
        match in_quote {
            Some(q) if c == q => in_quote = None,
            Some(_) => {}
            None => match c {
                '"' | '\'' => in_quote = Some(c),
                '>' => {
                    let after = flat_next(t, pos)?;
                    return Some((name, closing, prev_was_slash, after));
                }
                _ => {}
            },
        }
        prev_was_slash = c == '/';
        pos = flat_next(t, pos)?;
    }
}

/// The innermost element whose extent `[open_start, close_end)` contains
/// `contains`, scanning backward for its `<` from `scan`:
/// `(open_start, inner_start, close_start, close_end)`. Only ever walks
/// from `scan` outward to the enclosing tags themselves — never the whole
/// buffer — so it costs the same near the start of a huge document as
/// near the end.
fn enclosing_tag<B: TextBuffer + ?Sized>(
    t: &Text<'_, B>,
    mut scan: Pos,
    contains: Pos,
) -> Option<(Pos, Pos, Pos, Pos)> {
    loop {
        while flat_char(t, scan) != '<' {
            scan = flat_prev(t, scan)?;
        }
        let open_start = scan;
        if let Some((name, false, false, inner_start)) = parse_tag(t, open_start) {
            let mut depth = 1usize;
            let mut fwd = inner_start;
            loop {
                if flat_char(t, fwd) != '<' {
                    match flat_next(t, fwd) {
                        Some(p) => {
                            fwd = p;
                            continue;
                        }
                        None => break,
                    }
                }
                match parse_tag(t, fwd) {
                    Some((tname, tclosing, tself, tend)) => {
                        if tname == name {
                            if tclosing {
                                depth -= 1;
                                if depth == 0 {
                                    if contains < tend {
                                        return Some((open_start, inner_start, fwd, tend));
                                    }
                                    break;
                                }
                            } else if !tself {
                                depth += 1;
                            }
                        }
                        fwd = tend;
                    }
                    None => match flat_next(t, fwd) {
                        Some(p) => fwd = p,
                        None => break,
                    },
                }
            }
        }
        scan = flat_prev(t, open_start)?;
    }
}

/// `it`/`at`: the `count`-th enclosing HTML/XML element. `at` is the whole
/// element including its tags; `it` is what is between them. Tag names
/// match case-insensitively; comments, doctypes and self-closing tags
/// don't open an element.
pub fn tag<B: TextBuffer + ?Sized>(
    buf: &B,
    pos: Pos,
    count: usize,
    around: bool,
) -> Option<TextObject> {
    let t = Text::new(buf);
    let cursor = t.clamp(pos);
    let mut level = enclosing_tag(&t, cursor, cursor)?;
    for _ in 1..count.max(1) {
        let outer_scan = flat_prev(&t, level.0)?;
        level = enclosing_tag(&t, outer_scan, level.0)?;
    }
    let (open_start, inner_start, close_start, close_end) = level;
    let (start, end) = if around {
        (open_start, close_end)
    } else {
        (inner_start, close_start)
    };
    Some(TextObject::charwise(start, end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use quadraui_text::VecBuffer;

    fn p(line: usize, col: usize) -> Pos {
        Pos::new(line, col)
    }

    fn text_of(buf: &VecBuffer, obj: TextObject) -> String {
        let r = obj.range;
        let lines: Vec<String> = (0..buf.line_count())
            .map(|i| buf.line(i).unwrap().into_owned())
            .collect();
        let mut out = String::new();
        let mut at = r.start;
        while at < r.end {
            let line: Vec<char> = lines[at.line].chars().collect();
            if at.col < line.len() {
                out.push(line[at.col]);
                at.col += 1;
            } else {
                out.push('\n');
                at = p(at.line + 1, 0);
            }
        }
        out
    }

    fn sel(text: &str, pos: Pos, count: usize, around: bool, obj: char) -> Option<String> {
        let buf = VecBuffer::from_text(text);
        select(&buf, &HostContext::default(), pos, count, around, obj).map(|o| text_of(&buf, o))
    }

    #[test]
    fn iw_and_aw() {
        let text = "foo bar.baz  qux";
        assert_eq!(sel(text, p(0, 5), 1, false, 'w').as_deref(), Some("bar"));
        // `bar` has punctuation, not white space, after it: `aw` takes the
        // white space before it instead.
        assert_eq!(sel(text, p(0, 5), 1, true, 'w').as_deref(), Some(" bar"));
        assert_eq!(sel(text, p(0, 0), 1, true, 'w').as_deref(), Some("foo "));
        // Last word, no trailing white: the leading white space instead.
        assert_eq!(sel(text, p(0, 13), 1, true, 'w').as_deref(), Some("  qux"));
        // On blanks: `iw` is the blanks, `aw` the blanks plus the next word.
        assert_eq!(sel(text, p(0, 11), 1, false, 'w').as_deref(), Some("  "));
        assert_eq!(sel(text, p(0, 11), 1, true, 'w').as_deref(), Some("  qux"));
        // Counts: `3iw` is three runs, `2aw` two words with white space.
        assert_eq!(
            sel(text, p(0, 0), 3, false, 'w').as_deref(),
            Some("foo bar")
        );
        assert_eq!(sel(text, p(0, 0), 2, true, 'w').as_deref(), Some("foo bar"));
        // Indent before the word is never taken.
        assert_eq!(sel("  foo", p(0, 3), 1, true, 'w').as_deref(), Some("foo"));
    }

    #[test]
    fn iw_and_aw_big_word() {
        let text = "a foo.bar-baz c";
        assert_eq!(
            sel(text, p(0, 4), 1, false, 'W').as_deref(),
            Some("foo.bar-baz")
        );
        assert_eq!(
            sel(text, p(0, 4), 1, true, 'W').as_deref(),
            Some("foo.bar-baz ")
        );
    }

    #[test]
    fn is_and_as() {
        let text = "One two.  Three four.  Five.";
        assert_eq!(
            sel(text, p(0, 12), 1, false, 's').as_deref(),
            Some("Three four.")
        );
        assert_eq!(
            sel(text, p(0, 12), 1, true, 's').as_deref(),
            Some("Three four.  ")
        );
        // Last sentence: no white after, so `as` takes the white before.
        assert_eq!(
            sel(text, p(0, 24), 1, true, 's').as_deref(),
            Some("  Five.")
        );
        // On the white space between sentences, `is` is that white space.
        assert_eq!(sel(text, p(0, 8), 1, false, 's').as_deref(), Some("  "));
        assert_eq!(
            sel(text, p(0, 0), 2, false, 's').as_deref(),
            Some("One two.  ")
        );
    }

    #[test]
    fn ip_and_ap_are_linewise() {
        let text = "a\nb\n\n \nc\nd";
        let buf = VecBuffer::from_text(text);
        let ctx = HostContext::default();
        let ip = select(&buf, &ctx, p(0, 0), 1, false, 'p').unwrap();
        assert!(ip.linewise);
        assert_eq!(ip.range, Range::new(p(0, 0), p(1, 1)));
        // `ap` takes the blank (and white-only) lines after it.
        let ap = select(&buf, &ctx, p(1, 0), 1, true, 'p').unwrap();
        assert_eq!(ap.range, Range::new(p(0, 0), p(3, 1)));
        // At the end, `ap` takes the blank lines before instead.
        let ap = select(&buf, &ctx, p(4, 0), 1, true, 'p').unwrap();
        assert_eq!(ap.range, Range::new(p(2, 0), p(5, 1)));
        // `2ip` from a paragraph: it plus the blank run after.
        let ip2 = select(&buf, &ctx, p(0, 0), 2, false, 'p').unwrap();
        assert_eq!(ip2.range, Range::new(p(0, 0), p(3, 1)));
        assert_eq!(select(&buf, &ctx, p(0, 0), 9, true, 'p'), None);
    }

    #[test]
    fn bracket_blocks() {
        let text = "f(a, (b), c)";
        assert_eq!(sel(text, p(0, 6), 1, false, '(').as_deref(), Some("b"));
        assert_eq!(sel(text, p(0, 6), 1, true, 'b').as_deref(), Some("(b)"));
        assert_eq!(
            sel(text, p(0, 6), 2, false, ')').as_deref(),
            Some("a, (b), c")
        );
        assert_eq!(sel(text, p(0, 6), 3, false, '('), None);
        // On the opening bracket itself.
        assert_eq!(
            sel(text, p(0, 1), 1, false, '(').as_deref(),
            Some("a, (b), c")
        );
        // Not inside any block: the next one after the cursor.
        assert_eq!(
            sel("x [1] [2]", p(0, 0), 1, false, '[').as_deref(),
            Some("1")
        );
        assert_eq!(
            sel("a <b> c", p(0, 3), 1, true, '<').as_deref(),
            Some("<b>")
        );
        // Empty block: nothing inside.
        assert_eq!(sel("f()", p(0, 1), 1, false, '(').as_deref(), Some(""));
        assert_eq!(sel("no brackets", p(0, 0), 1, false, '('), None);
    }

    #[test]
    fn multiline_inner_block_keeps_brackets_on_their_lines() {
        let text = "fn x() {\n    a;\n    b;\n}";
        assert_eq!(
            sel(text, p(1, 4), 1, false, 'B').as_deref(),
            Some("    a;\n    b;\n")
        );
        assert_eq!(
            sel(text, p(1, 4), 1, true, '{').as_deref(),
            Some("{\n    a;\n    b;\n}")
        );
    }

    #[test]
    fn quotes() {
        let text = r#"x = "a \"b\" c" + 'd'"#;
        assert_eq!(
            sel(text, p(0, 6), 1, false, '"').as_deref(),
            Some(r#"a \"b\" c"#)
        );
        assert_eq!(
            sel(text, p(0, 6), 1, true, '"').as_deref(),
            Some(r#""a \"b\" c" "#)
        );
        // On the opening quote; and a count of 2 includes the quotes.
        assert_eq!(
            sel(text, p(0, 4), 1, false, '"').as_deref(),
            Some(r#"a \"b\" c"#)
        );
        assert_eq!(
            sel(text, p(0, 6), 2, false, '"').as_deref(),
            Some(r#""a \"b\" c""#)
        );
        // Before any quote: the first string after the cursor.
        assert_eq!(sel(text, p(0, 0), 1, false, '\'').as_deref(), Some("d"));
        // Last string: no white after, so `a'` takes the white before.
        assert_eq!(sel(text, p(0, 19), 1, true, '\'').as_deref(), Some(" 'd'"));
        assert_eq!(
            sel("say `hi`", p(0, 6), 1, false, '`').as_deref(),
            Some("hi")
        );
        assert_eq!(sel("no quotes", p(0, 0), 1, false, '"'), None);
    }

    #[test]
    fn tags() {
        let text = "<div><p class=\"x\">hi <b>there</b></p>\n</div>";
        assert_eq!(sel(text, p(0, 25), 1, false, 't').as_deref(), Some("there"));
        assert_eq!(
            sel(text, p(0, 25), 1, true, 't').as_deref(),
            Some("<b>there</b>")
        );
        assert_eq!(
            sel(text, p(0, 25), 2, false, 't').as_deref(),
            Some("hi <b>there</b>")
        );
        assert_eq!(
            sel(text, p(0, 19), 2, false, 't').as_deref(),
            Some("<p class=\"x\">hi <b>there</b></p>\n")
        );
        assert_eq!(sel(text, p(0, 25), 9, false, 't'), None);
        assert_eq!(sel("<a></a>", p(0, 1), 1, false, 't').as_deref(), Some(""));
    }

    #[test]
    fn di_round_bracket_with_no_enclosing_bracket_sets_command_failed() {
        use crate::engine::VimEngine;
        use quadraui_text::Key;

        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        for c in "di(".chars() {
            engine.handle_key(&mut buf, &ctx, Key::Char(c));
        }
        // Vim's own bell-on-failure, read back by `crate::macros::play` to
        // abort a macro right here instead of running its later keys as if
        // the delete had happened.
        assert!(engine.command_failed);
        assert_eq!(buf.text(), "abc");
    }

    #[test]
    fn vi_round_bracket_with_no_enclosing_bracket_sets_command_failed() {
        use crate::engine::VimEngine;
        use quadraui_text::Key;

        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        for c in "vi(".chars() {
            engine.handle_key(&mut buf, &ctx, Key::Char(c));
        }
        assert!(engine.command_failed);
    }
}
