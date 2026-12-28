//! Cursor motions as pure functions over a [`TextBuffer`], a starting
//! [`Pos`] and the host's [`HostContext`] — callable without
//! [`VimEngine`](crate::VimEngine) or its key grammar, so a host with its
//! own keymap can delegate a single motion (`w`, `%`, `}`, …) here.
//!
//! Every function ports the semantics of Vim's own implementation
//! (`search.c`'s `fwd_word`/`bck_word`/`end_word`/`bckend_word`/`findsent`,
//! `textobject.c`'s `findpar`, `findmatchlimit`, `normal.c`'s `nv_*`
//! handlers) rather than approximating them, using the same position model
//! Vim does: every line has one extra "NUL" position at `col == line_len`
//! that the `inc`/`dec` primitives step through between lines, and that
//! counts as white space for the word classes. A motion never *returns* a
//! position on that NUL unless the line is empty — Normal mode's cursor is
//! always on a character.
//!
//! Columns are `char` indices; *display* columns (what `j`/`k` remember in
//! `curswant`, and what `|` counts) expand a tab to the next multiple of
//! [`HostContext::tabstop`] and count a character as
//! [`HostContext::display_width`] cells, so a wide CJK character or emoji
//! occupies two.

use std::cell::RefCell;

use quadraui_text::{Pos, TextBuffer};

use crate::engine::HostContext;

/// `curswant` value meaning "end of line", set by `$` — Vim's `MAXCOL`.
pub const CURSWANT_EOL: usize = usize::MAX;

// ---------------------------------------------------------------------
// Buffer access in Vim's position model.
// ---------------------------------------------------------------------

/// Read-only view over a [`TextBuffer`] with Vim's `inc`/`dec` stepping,
/// caching the most recently read line as `char`s so a scan along one line
/// doesn't re-decode it for every column.
pub(crate) struct Text<'a, B: TextBuffer + ?Sized> {
    buf: &'a B,
    cache: RefCell<Option<(usize, Vec<char>)>>,
}

impl<'a, B: TextBuffer + ?Sized> Text<'a, B> {
    pub(crate) fn new(buf: &'a B) -> Self {
        Self {
            buf,
            cache: RefCell::new(None),
        }
    }

    pub(crate) fn line_count(&self) -> usize {
        self.buf.line_count().max(1)
    }

    pub(crate) fn last_line(&self) -> usize {
        self.line_count() - 1
    }

    fn load(&self, line: usize) {
        let mut cache = self.cache.borrow_mut();
        if cache.as_ref().is_none_or(|(l, _)| *l != line) {
            let chars = self
                .buf
                .line(line)
                .map(|s| s.chars().collect())
                .unwrap_or_default();
            *cache = Some((line, chars));
        }
    }

    /// Runs `f` over line `line`'s characters.
    pub(crate) fn with_line<R>(&self, line: usize, f: impl FnOnce(&[char]) -> R) -> R {
        self.load(line);
        let cache = self.cache.borrow();
        f(cache
            .as_ref()
            .map_or(&[][..], |(_, chars)| chars.as_slice()))
    }

    pub(crate) fn line_len(&self, line: usize) -> usize {
        self.with_line(line, <[char]>::len)
    }

    /// The character at `pos`, or `None` on the line's NUL position (or
    /// past it).
    pub(crate) fn char_at(&self, pos: Pos) -> Option<char> {
        self.with_line(pos.line, |l| l.get(pos.col).copied())
    }

    pub(crate) fn is_empty_line(&self, line: usize) -> bool {
        self.line_len(line) == 0
    }

    /// Whether `line` is empty or holds only spaces and tabs — Vim's
    /// `linewhite()`.
    pub(crate) fn is_white_line(&self, line: usize) -> bool {
        self.with_line(line, |l| l.iter().all(|&c| is_white(c)))
    }

    /// Clamps `pos` into the buffer, allowing the NUL position.
    pub(crate) fn clamp(&self, pos: Pos) -> Pos {
        let line = pos.line.min(self.last_line());
        Pos::new(line, pos.col.min(self.line_len(line)))
    }

    /// Vim's `inc()`: one character forward. Returns `0` within a line, `2`
    /// when it lands on the line's NUL, `1` when it crosses to the start of
    /// the next line, and `-1` (without moving) at the end of the buffer.
    pub(crate) fn inc(&self, pos: &mut Pos) -> i32 {
        let len = self.line_len(pos.line);
        if pos.col < len {
            pos.col += 1;
            return if pos.col < len { 0 } else { 2 };
        }
        if pos.line < self.last_line() {
            pos.line += 1;
            pos.col = 0;
            return 1;
        }
        -1
    }

    /// Vim's `dec()`: one character backward. Returns `0` within a line,
    /// `1` when it crosses onto the previous line's NUL, and `-1` (without
    /// moving) at the start of the buffer.
    pub(crate) fn dec(&self, pos: &mut Pos) -> i32 {
        if pos.col > 0 {
            pos.col = pos.col.min(self.line_len(pos.line)) - 1;
            return 0;
        }
        if pos.line > 0 {
            pos.line -= 1;
            pos.col = self.line_len(pos.line);
            return 1;
        }
        -1
    }

    /// Vim's `incl()`: [`Text::inc`], skipping over a non-empty line's NUL.
    pub(crate) fn incl(&self, pos: &mut Pos) -> i32 {
        let mut r = self.inc(pos);
        if r >= 1 && pos.col > 0 {
            r = self.inc(pos);
        }
        r
    }

    /// Vim's `decl()`: [`Text::dec`], skipping over a non-empty line's NUL.
    pub(crate) fn decl(&self, pos: &mut Pos) -> i32 {
        let mut r = self.dec(pos);
        if r == 1 && pos.col > 0 {
            r = self.dec(pos);
        }
        r
    }

    /// Steps `pos` back off a non-empty line's NUL onto its last character
    /// — Vim's `adjust_cursor()`, applied after a forward motion so Normal
    /// mode's cursor never rests past the end of the line.
    pub(crate) fn adjust_off_nul(&self, mut pos: Pos) -> Pos {
        let len = self.line_len(pos.line);
        if pos.col >= len {
            pos.col = len.saturating_sub(1);
        }
        pos
    }
}

/// Vim's `VIM_ISWHITE`: a space or a tab — not every Unicode white space.
pub(crate) fn is_white(c: char) -> bool {
    c == ' ' || c == '\t'
}

// ---------------------------------------------------------------------
// Word classes ('iskeyword', utf_class).
// ---------------------------------------------------------------------

/// A parsed `'iskeyword'` value: which of the first 256 code points are
/// keyword characters. Code points above 255 are classified by
/// [`utf_class`] instead, as in Vim, so `'iskeyword'` can't change them.
#[derive(Clone)]
pub(crate) struct Keyword {
    table: [bool; 256],
}

impl Keyword {
    /// Parses Vim's `'iskeyword'` syntax (`:h 'isfname'`): comma-separated
    /// parts, each a character or decimal code point, an `a-b` range of
    /// either, `@` for every alphabetic character, `@-@` for `@` itself,
    /// and a leading `^` excluding instead of including. A malformed part
    /// is skipped.
    pub(crate) fn parse(spec: &str) -> Self {
        let mut table = [false; 256];
        for part in spec.split(',').filter(|p| !p.is_empty()) {
            let (exclude, body) = match part.strip_prefix('^') {
                Some(rest) if !rest.is_empty() => (true, rest),
                _ => (false, part),
            };
            let Some((lo, hi, alpha)) = parse_keyword_part(body) else {
                continue;
            };
            for c in lo..=hi.min(255) {
                let ch = char::from_u32(c).unwrap_or('\0');
                if !alpha || ch.is_alphabetic() {
                    table[c as usize] = !exclude;
                }
            }
        }
        Self { table }
    }

    pub(crate) fn contains(&self, c: char) -> bool {
        (c as u32) < 256 && self.table[c as usize]
    }

    /// The `[...]`-body fragments `\k` / `\K` expand to when this table is
    /// the active `'iskeyword'` (`:h /\k`, `:h /\K`) — derived from the same
    /// parsed `table` [`Keyword::contains`] already reads, rather than
    /// re-parsing the `'iskeyword'` spec a second time. `\K` excludes
    /// (ASCII) digits.
    pub(crate) fn regex_class_bodies(&self) -> (String, String) {
        (
            self.regex_class_body(|_| true),
            self.regex_class_body(|c| !c.is_ascii_digit()),
        )
    }

    fn regex_class_body(&self, keep: impl Fn(char) -> bool) -> String {
        let mut body = String::new();
        let mut i: u32 = 0;
        while i < 256 {
            let c = char::from_u32(i).unwrap_or('\0');
            if !(self.table[i as usize] && keep(c)) {
                i += 1;
                continue;
            }
            let start = i;
            while i < 256 {
                let cc = char::from_u32(i).unwrap_or('\0');
                if !(self.table[i as usize] && keep(cc)) {
                    break;
                }
                i += 1;
            }
            push_class_range(&mut body, start, i - 1);
        }
        body
    }
}

/// Appends one character to a regex `[...]`-class body, backslash-escaping
/// it if it would otherwise end or alter the class (`]`, `^`, `-`, `\`).
fn push_class_char(body: &mut String, c: char) {
    if matches!(c, '\\' | ']' | '^' | '-') {
        body.push('\\');
    }
    body.push(c);
}

/// Appends the inclusive code point range `start..=end` to a regex
/// `[...]`-class body, as a single character when the range has only one.
fn push_class_range(body: &mut String, start: u32, end: u32) {
    push_class_char(body, char::from_u32(start).unwrap_or('\0'));
    if end > start {
        body.push('-');
        push_class_char(body, char::from_u32(end).unwrap_or('\0'));
    }
}

/// Parses one `'iskeyword'` part (without any `^`) into an inclusive code
/// point range plus whether it is the `@` "alphabetic" shorthand.
fn parse_keyword_part(body: &str) -> Option<(u32, u32, bool)> {
    let chars: Vec<char> = body.chars().collect();
    let mut i = 0;
    let lo = parse_keyword_char(&chars, &mut i)?;
    let mut hi = None;
    if chars.get(i) == Some(&'-') && i + 1 < chars.len() {
        i += 1;
        hi = Some(parse_keyword_char(&chars, &mut i)?);
    }
    if i != chars.len() {
        return None;
    }
    match hi {
        None if lo == '@' as u32 => Some((1, 255, true)),
        None => Some((lo, lo, false)),
        Some(hi) if hi >= lo => Some((lo, hi, false)),
        Some(_) => None,
    }
}

fn parse_keyword_char(chars: &[char], i: &mut usize) -> Option<u32> {
    let first = *chars.get(*i)?;
    if first.is_ascii_digit() {
        let start = *i;
        while chars.get(*i).is_some_and(char::is_ascii_digit) {
            *i += 1;
        }
        chars[start..*i].iter().collect::<String>().parse().ok()
    } else {
        *i += 1;
        Some(first as u32)
    }
}

/// Vim's `utf_class()`: `0` for blank, `1` for punctuation, `2` for a
/// keyword character, `3` for emoji, and a script-specific value (the
/// script's first code point) for CJK ideographs, kana, Hangul, … so a word
/// motion stops where the script changes.
pub(crate) fn utf_class(c: char, kw: &Keyword) -> u32 {
    let cp = c as u32;
    if cp < 0x100 {
        if c == ' ' || c == '\t' || c == '\0' || cp == 0xa0 {
            return 0;
        }
        return if kw.contains(c) { 2 } else { 1 };
    }
    if is_emoji(cp) {
        return 3;
    }
    // A subset of Vim's `classes[]` table in `mbyte.c`, sorted by start.
    const CLASSES: &[(u32, u32, u32)] = &[
        (0x037e, 0x037e, 1),
        (0x0387, 0x0387, 1),
        (0x055a, 0x055f, 1),
        (0x0589, 0x0589, 1),
        (0x05be, 0x05be, 1),
        (0x05c0, 0x05c0, 1),
        (0x05c3, 0x05c3, 1),
        (0x05f3, 0x05f4, 1),
        (0x060c, 0x060c, 1),
        (0x061b, 0x061b, 1),
        (0x061f, 0x061f, 1),
        (0x066a, 0x066d, 1),
        (0x06d4, 0x06d4, 1),
        (0x0700, 0x070d, 1),
        (0x0964, 0x0965, 1),
        (0x0970, 0x0970, 1),
        (0x0df4, 0x0df4, 1),
        (0x0e4f, 0x0e4f, 1),
        (0x0e5a, 0x0e5b, 1),
        (0x0f04, 0x0f12, 1),
        (0x0f3a, 0x0f3d, 1),
        (0x0f85, 0x0f85, 1),
        (0x104a, 0x104f, 1),
        (0x10fb, 0x10fb, 1),
        (0x1361, 0x1368, 1),
        (0x166d, 0x166e, 1),
        (0x1680, 0x1680, 0),
        (0x169b, 0x169c, 1),
        (0x16eb, 0x16ed, 1),
        (0x1735, 0x1736, 1),
        (0x17d4, 0x17dc, 1),
        (0x1800, 0x180a, 1),
        (0x2000, 0x200b, 0),
        (0x200c, 0x2027, 1),
        (0x2028, 0x2029, 0),
        (0x202a, 0x202e, 1),
        (0x202f, 0x202f, 0),
        (0x2030, 0x205e, 1),
        (0x205f, 0x205f, 0),
        (0x2060, 0x206f, 1),
        (0x2070, 0x207f, 0x2070),
        (0x2080, 0x2094, 0x2080),
        (0x20a0, 0x27ff, 1),
        (0x2800, 0x28ff, 0x2800),
        (0x2900, 0x2998, 1),
        (0x29d8, 0x29db, 1),
        (0x29fc, 0x29fd, 1),
        (0x2e00, 0x2e7f, 1),
        (0x3000, 0x3000, 0),
        (0x3001, 0x3020, 1),
        (0x3030, 0x3030, 1),
        (0x303d, 0x303d, 1),
        (0x3040, 0x309f, 0x3040),
        (0x30a0, 0x30ff, 0x30a0),
        (0x3300, 0x9fff, 0x4e00),
        (0xac00, 0xd7a3, 0xac00),
        (0xf900, 0xfaff, 0x4e00),
        (0xfd3e, 0xfd3f, 1),
        (0xfe30, 0xfe6b, 1),
        (0xff00, 0xff0f, 1),
        (0xff1a, 0xff20, 1),
        (0xff3b, 0xff40, 1),
        (0xff5b, 0xff65, 1),
        (0x1d000, 0x1d24f, 1),
        (0x1d400, 0x1d7ff, 1),
        (0x1f000, 0x1f2ff, 1),
        (0x1f300, 0x1f9ff, 1),
        (0x20000, 0x2a6df, 0x4e00),
        (0x2a700, 0x2b73f, 0x4e00),
        (0x2b740, 0x2b81f, 0x4e00),
        (0x2f800, 0x2fa1f, 0x4e00),
    ];
    for &(lo, hi, class) in CLASSES {
        if cp < lo {
            break;
        }
        if cp <= hi {
            return class;
        }
    }
    2
}

/// Emoji code points Vim's `emoji_all` table classes as `3`.
fn is_emoji(cp: u32) -> bool {
    matches!(cp,
        0x203c | 0x2049 | 0x2122 | 0x2139 | 0x2194..=0x2199 | 0x21a9..=0x21aa
        | 0x231a..=0x231b | 0x2328 | 0x23cf | 0x23e9..=0x23f3 | 0x23f8..=0x23fa
        | 0x24c2 | 0x25aa..=0x25ab | 0x25b6 | 0x25c0 | 0x25fb..=0x25fe
        | 0x2600..=0x27bf | 0x2934..=0x2935 | 0x2b05..=0x2b07 | 0x2b1b..=0x2b1c
        | 0x2b50 | 0x2b55 | 0x3030 | 0x303d | 0x3297 | 0x3299
        | 0x1f004 | 0x1f0cf | 0x1f170..=0x1f251 | 0x1f300..=0x1faff)
}

/// Vim's `cls()` at a position: the word class of the character there, `0`
/// on a NUL; with `big`, every non-blank class collapses to `1` (`WORD`).
pub(crate) fn cls<B: TextBuffer + ?Sized>(
    t: &Text<'_, B>,
    kw: &Keyword,
    pos: Pos,
    big: bool,
) -> u32 {
    let class = match t.char_at(pos) {
        None => 0,
        Some(c) => utf_class(c, kw),
    };
    if big && class != 0 {
        1
    } else {
        class
    }
}

// ---------------------------------------------------------------------
// Display columns (curswant).
// ---------------------------------------------------------------------

/// Display cells `c` occupies when it starts at display column `vcol`.
pub(crate) fn cells(ctx: &HostContext, c: char, vcol: usize) -> usize {
    if c == '\t' {
        let ts = ctx.tabstop.max(1);
        ts - vcol % ts
    } else {
        (ctx.display_width)(c)
    }
}

/// The display column Vim's Normal-mode cursor sits at for `pos` — what a
/// motion that "sets curswant" records for a later `j`/`k`. That is the
/// character's first cell, except for a tab, where the cursor is drawn on
/// (and remembers) the tab's last cell.
pub fn display_col<B: TextBuffer + ?Sized>(buf: &B, ctx: &HostContext, pos: Pos) -> usize {
    let t = Text::new(buf);
    t.with_line(pos.line, |line| {
        let mut vcol = 0;
        for (i, &c) in line.iter().enumerate() {
            let w = cells(ctx, c, vcol);
            if i == pos.col {
                return if c == '\t' { vcol + w - 1 } else { vcol };
            }
            vcol += w;
        }
        vcol
    })
}

/// The column of the character on `line` covering display column `want` —
/// Vim's `coladvance()` in Normal mode. A `want` past the end of the line
/// (including [`CURSWANT_EOL`]) lands on the last character.
pub fn col_for_display_col<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    line: usize,
    want: usize,
) -> usize {
    let t = Text::new(buf);
    col_for_vcol(&t, ctx, line, want)
}

fn col_for_vcol<B: TextBuffer + ?Sized>(
    t: &Text<'_, B>,
    ctx: &HostContext,
    line: usize,
    want: usize,
) -> usize {
    t.with_line(line, |chars| {
        let mut vcol = 0usize;
        for (i, &c) in chars.iter().enumerate() {
            vcol += cells(ctx, c, vcol);
            if vcol > want {
                return i;
            }
        }
        chars.len().saturating_sub(1)
    })
}

// ---------------------------------------------------------------------
// Left/right, up/down, line positions.
// ---------------------------------------------------------------------

/// `h` (and `<BS>`/`<Left>` with `wrap_flag` `"b"`/`"<"`): `count`
/// characters left, wrapping onto the previous line's last character only
/// when `'whichwrap'` contains `wrap_flag`. Stops early at the start of the
/// buffer or a line it may not wrap past.
pub fn left<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    pos: Pos,
    count: usize,
    wrap_flag: &str,
) -> Pos {
    let t = Text::new(buf);
    let mut pos = t.adjust_off_nul(t.clamp(pos));
    for _ in 0..count {
        if pos.col > 0 {
            pos.col -= 1;
        } else if ctx.wraps(wrap_flag) && pos.line > 0 {
            pos.line -= 1;
            pos.col = t.line_len(pos.line).saturating_sub(1);
        } else {
            break;
        }
    }
    pos
}

/// `l` (and `<Space>`/`<Right>` with `wrap_flag` `"s"`/`">"`): `count`
/// characters right, wrapping onto the next line's first character only
/// when `'whichwrap'` contains `wrap_flag`.
pub fn right<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    pos: Pos,
    count: usize,
    wrap_flag: &str,
) -> Pos {
    let t = Text::new(buf);
    let mut pos = t.adjust_off_nul(t.clamp(pos));
    for _ in 0..count {
        let max_col = t.line_len(pos.line).saturating_sub(1);
        if pos.col < max_col {
            pos.col += 1;
        } else if ctx.wraps(wrap_flag) && pos.line < t.last_line() {
            pos.line += 1;
            pos.col = 0;
        } else {
            break;
        }
    }
    pos
}

/// Visual mode's own `l`: like [`right`], except the cursor may rest one
/// past a line's last char instead of stopping on it (`:h v_l`'s own
/// Vim-source behaviour, the same "one past the end" Visual mode already
/// gets for `j`/`k`/`gg`/`G` — see [`crate::engine::VimEngine::line_jump_to`]'s
/// doc comment). Normal mode's own `l` ([`VimEngine::handle_normal_key`])
/// calls [`right`] directly and never reaches this.
pub(crate) fn right_visual<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    pos: Pos,
    count: usize,
) -> Pos {
    let t = Text::new(buf);
    let mut pos = t.adjust_off_nul(t.clamp(pos));
    for _ in 0..count {
        let max_col = t.line_len(pos.line);
        if pos.col < max_col {
            pos.col += 1;
        } else if ctx.wraps("l") && pos.line < t.last_line() {
            pos.line += 1;
            pos.col = 0;
        } else {
            break;
        }
    }
    pos
}

/// The line `count` lines below (`delta > 0`) or above `line`, clamped to
/// the buffer — Vim's `cursor_down`/`cursor_up`, which move as far as
/// possible but fail (`None`) when already on the last/first line and asked
/// to move at all.
pub fn line_offset<B: TextBuffer + ?Sized>(
    buf: &B,
    line: usize,
    count: usize,
    down: bool,
) -> Option<usize> {
    let last = buf.line_count().max(1) - 1;
    let line = line.min(last);
    if count == 0 {
        return Some(line);
    }
    if down {
        (line < last).then(|| (line + count).min(last))
    } else {
        (line > 0).then(|| line.saturating_sub(count))
    }
}

/// `j` (`down`) / `k`: `count` lines down or up, landing on the character
/// covering display column `curswant` (see [`display_col`]). `None` when
/// the cursor is already on the last (`j`) or first (`k`) line.
pub fn vertical<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    pos: Pos,
    curswant: usize,
    count: usize,
    down: bool,
) -> Option<Pos> {
    let line = line_offset(buf, pos.line, count, down)?;
    Some(Pos::new(
        line,
        col_for_display_col(buf, ctx, line, curswant),
    ))
}

/// `^`: the first non-blank character of `line`, or its last character
/// when the line is only blanks (Vim's `beginline(BL_WHITE | BL_FIX)`).
pub fn first_non_blank<B: TextBuffer + ?Sized>(buf: &B, line: usize) -> Pos {
    let t = Text::new(buf);
    let line = line.min(t.last_line());
    let col = t.with_line(line, |chars| {
        chars
            .iter()
            .position(|&c| !is_white(c))
            .unwrap_or(chars.len().saturating_sub(1))
    });
    Pos::new(line, col)
}

/// `$` with a count: the last character of the line `count - 1` lines
/// below `pos`, or `None` when that many lines don't exist below the last
/// line (Vim moves nowhere then).
pub fn line_end<B: TextBuffer + ?Sized>(buf: &B, pos: Pos, count: usize) -> Option<Pos> {
    let line = line_offset(buf, pos.line, count.saturating_sub(1), true)?;
    Some(Pos::new(line, buf.line_len(line).saturating_sub(1)))
}

/// `g_`: the last non-blank character of the line `count - 1` lines below
/// `pos` (column 0 for an all-blank line).
pub fn last_non_blank<B: TextBuffer + ?Sized>(buf: &B, pos: Pos, count: usize) -> Option<Pos> {
    let line = line_offset(buf, pos.line, count.saturating_sub(1), true)?;
    let t = Text::new(buf);
    let col = t.with_line(line, |chars| {
        let mut col = chars.len().saturating_sub(1);
        while col > 0 && chars.get(col).is_some_and(|&c| is_white(c)) {
            col -= 1;
        }
        col
    });
    Some(Pos::new(line, col))
}

// ---------------------------------------------------------------------
// Screen lines: the wrap segments a buffer line occupies on screen.
// ---------------------------------------------------------------------

/// Wrap segment boundaries for `line`, as `(start_char, end_char)` pairs
/// — purely a display-time choice, never touching what's stored in the
/// buffer. Columns are `char` counts: a segment holds at most
/// `viewport_cols` characters.
///
/// `linebreak` selects which wrap behaviour to use:
/// - `false`: hard-break exactly at `viewport_cols`, splitting a word
///   mid-way if that's where the column falls.
/// - `true`: break at a word boundary (space, hyphen, or `/`) at or
///   before the column, falling back to a hard break only when no
///   boundary exists in the segment.
///
/// Always returns at least one segment (`(0, 0)` for an empty line).
pub fn wrap_segments(line: &str, viewport_cols: usize, linebreak: bool) -> Vec<(usize, usize)> {
    let chars: Vec<char> = line.chars().collect();
    let total = chars.len();
    if viewport_cols == 0 || total <= viewport_cols {
        return vec![(0, total)];
    }
    let mut segments = Vec::new();
    let mut pos = 0;
    while pos < total {
        let remaining = total - pos;
        if remaining <= viewport_cols {
            segments.push((pos, total));
            break;
        }
        let end = pos + viewport_cols;
        let mut break_at = end;
        if linebreak {
            for i in (pos + 1..=end).rev() {
                if chars[i - 1] == ' ' || chars[i - 1] == '-' || chars[i - 1] == '/' {
                    break_at = i;
                    break;
                }
            }
        }
        segments.push((pos, break_at));
        // Guarantees forward progress even when `linebreak` backs the
        // break point all the way up to `pos`.
        pos = break_at.max(pos + 1);
    }
    segments
}

/// The screen lines buffer line `line` occupies: its [`wrap_segments`] at
/// [`HostContext::window_width`] when [`HostContext::wrap`] is on,
/// otherwise the whole line as one. A line inside a closed fold is always
/// one screen line — the fold's header row.
pub fn screen_segments<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    line: usize,
) -> Vec<(usize, usize)> {
    let text = buf.line(line).unwrap_or_default();
    if !ctx.wrap || crate::scroll::fold_span(ctx, line).is_some() {
        return vec![(0, text.chars().count())];
    }
    wrap_segments(&text, ctx.window_width, ctx.linebreak)
}

/// Which of `segs` column `col` sits in: the first one that hasn't ended
/// by `col`, or the last one for a column at or past the line's end.
fn segment_index(segs: &[(usize, usize)], col: usize) -> usize {
    segs.iter()
        .position(|&(_, end)| col < end)
        .unwrap_or(segs.len().saturating_sub(1))
}

/// The Normal-mode cursor's last column on `segs[idx]`: its last
/// character (`0` on an empty line).
fn segment_last_col(segs: &[(usize, usize)], idx: usize) -> usize {
    let (start, end) = segs[idx];
    end.saturating_sub(1).max(start)
}

/// Display column the character at `col` of `chars` starts at.
fn vcol_before(chars: &[char], ctx: &HostContext, col: usize) -> usize {
    chars
        .iter()
        .take(col)
        .fold(0, |vcol, &c| vcol + cells(ctx, c, vcol))
}

/// The column on `segs[idx]` covering display column `offset`, counted
/// from the segment's own first cell — its last character when `offset`
/// runs past the segment's end.
fn col_in_segment(
    chars: &[char],
    ctx: &HostContext,
    segs: &[(usize, usize)],
    idx: usize,
    offset: usize,
) -> usize {
    let (start, end) = segs[idx];
    let base = vcol_before(chars, ctx, start);
    let mut vcol = base;
    for (i, &c) in chars.iter().enumerate().take(end).skip(start) {
        vcol += cells(ctx, c, vcol);
        if vcol - base > offset {
            return i;
        }
    }
    segment_last_col(segs, idx)
}

/// `gj`/`gk`: `count` screen lines down (`down`) or up from `pos`,
/// stepping through a wrapped line's segments before leaving it and
/// skipping a closed fold's hidden body the way `j`/`k` do. `want` is the
/// remembered display column (`curswant`, [`CURSWANT_EOL`] after `$`),
/// read as an offset into `pos`'s own screen line, so the cursor keeps
/// its screen column rather than its buffer column. Returns where the
/// cursor lands and the `curswant` it leaves behind, or `None` when `pos`
/// is already on the first/last screen line. Stops early, still moving,
/// when fewer than `count` screen lines remain.
pub fn screen_vertical<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    pos: Pos,
    want: usize,
    count: usize,
    down: bool,
) -> Option<(Pos, usize)> {
    let t = Text::new(buf);
    let mut line = pos.line.min(t.last_line());
    let mut segs = screen_segments(buf, ctx, line);
    let mut idx = segment_index(&segs, pos.col);
    let offset = if want == CURSWANT_EOL {
        CURSWANT_EOL
    } else {
        let base = t.with_line(line, |chars| vcol_before(chars, ctx, segs[idx].0));
        want.saturating_sub(base)
    };
    let mut moved = false;
    for _ in 0..count {
        if down && idx + 1 < segs.len() {
            idx += 1;
        } else if !down && idx > 0 {
            idx -= 1;
        } else {
            let next = if down {
                crate::scroll::next_visible_line(buf, ctx, line, 1)
            } else {
                crate::scroll::prev_visible_line(ctx, line, 1)
            };
            if next == line {
                break;
            }
            line = next;
            segs = screen_segments(buf, ctx, line);
            idx = if down { 0 } else { segs.len() - 1 };
        }
        moved = true;
    }
    if !moved {
        return None;
    }
    t.with_line(line, |chars| {
        if offset == CURSWANT_EOL {
            Some((Pos::new(line, segment_last_col(&segs, idx)), CURSWANT_EOL))
        } else {
            let col = col_in_segment(chars, ctx, &segs, idx, offset);
            let base = vcol_before(chars, ctx, segs[idx].0);
            Some((Pos::new(line, col), base + offset))
        }
    })
}

/// `g0`/`g<Home>`: the first character of `pos`'s screen line.
pub fn screen_line_start<B: TextBuffer + ?Sized>(buf: &B, ctx: &HostContext, pos: Pos) -> Pos {
    let segs = screen_segments(buf, ctx, pos.line);
    Pos::new(pos.line, segs[segment_index(&segs, pos.col)].0)
}

/// `g^`: the first non-blank character of `pos`'s screen line, or its
/// last character when the screen line is only blanks.
pub fn screen_line_first_non_blank<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    pos: Pos,
) -> Pos {
    let segs = screen_segments(buf, ctx, pos.line);
    let idx = segment_index(&segs, pos.col);
    let (start, end) = segs[idx];
    let t = Text::new(buf);
    let col = t.with_line(pos.line, |chars| {
        (start..end)
            .find(|&i| !is_white(chars[i]))
            .unwrap_or_else(|| segment_last_col(&segs, idx))
    });
    Pos::new(pos.line, col)
}

/// `g$`/`g<End>` with a count: the last character of the screen line
/// `count - 1` screen lines below `pos`'s, or `None` when there is no
/// screen line below to move to at all.
pub fn screen_line_end<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    pos: Pos,
    count: usize,
) -> Option<Pos> {
    let pos = if count > 1 {
        screen_vertical(buf, ctx, pos, 0, count - 1, true)?.0
    } else {
        pos
    };
    let segs = screen_segments(buf, ctx, pos.line);
    Some(Pos::new(
        pos.line,
        segment_last_col(&segs, segment_index(&segs, pos.col)),
    ))
}

/// `gm`: half a window width ([`HostContext::window_width`]) right of the
/// start of `pos`'s screen line, or as far as that screen line reaches.
pub fn screen_line_middle<B: TextBuffer + ?Sized>(buf: &B, ctx: &HostContext, pos: Pos) -> Pos {
    let segs = screen_segments(buf, ctx, pos.line);
    let idx = segment_index(&segs, pos.col);
    let t = Text::new(buf);
    let col = t.with_line(pos.line, |chars| {
        col_in_segment(chars, ctx, &segs, idx, ctx.window_width / 2)
    });
    Pos::new(pos.line, col)
}

/// `gM`: `percent` percent of the way across `pos`'s whole line text, by
/// display width — halfway (`50`) for a bare `gM`, regardless of how the
/// line wraps.
pub fn line_text_percent<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    pos: Pos,
    percent: usize,
) -> Pos {
    let t = Text::new(buf);
    let width = t.with_line(pos.line, |chars| vcol_before(chars, ctx, chars.len()));
    let want = width.saturating_mul(percent) / 100;
    Pos::new(pos.line, col_for_vcol(&t, ctx, pos.line, want))
}

/// `[count]go`: the character at byte `count` of the buffer (1-based,
/// each line break counting as one byte), or the buffer's last character
/// when `count` runs past its end. A byte inside a multi-byte character
/// lands on that character.
pub fn byte_offset<B: TextBuffer + ?Sized>(buf: &B, count: usize) -> Pos {
    let mut remaining = count.saturating_sub(1);
    let last = buf.line_count().saturating_sub(1);
    for line in 0..=last {
        let text = buf.line(line).unwrap_or_default();
        let bytes = text.len() + 1;
        if remaining < bytes || line == last {
            let col = text
                .char_indices()
                .take_while(|&(b, _)| b <= remaining)
                .count()
                .saturating_sub(1);
            return Pos::new(line, col);
        }
        remaining -= bytes;
    }
    Pos::new(last, 0)
}

/// Where a line-wise jump (`gg`, `G`, `N%`, …) lands on `line`: its first
/// non-blank with `'startofline'`, otherwise the character covering
/// display column `curswant` (Vim's `beginline(BL_SOL | BL_FIX)`).
pub fn line_jump<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    line: usize,
    curswant: usize,
) -> Pos {
    let line = line.min(buf.line_count().max(1) - 1);
    if ctx.startofline {
        first_non_blank(buf, line)
    } else {
        Pos::new(line, col_for_display_col(buf, ctx, line, curswant))
    }
}

/// `gg` / `G`: with `count`, line `count` (1-based, clamped to the buffer);
/// without, the first (`last == false`) or last line. Lands per
/// [`line_jump`].
pub fn goto_line<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    count: Option<usize>,
    last: bool,
    curswant: usize,
) -> Pos {
    let line_count = buf.line_count().max(1);
    let line = match count {
        Some(n) => n.clamp(1, line_count) - 1,
        None if last => line_count - 1,
        None => 0,
    };
    line_jump(buf, ctx, line, curswant)
}

/// `N%`: the line `N` percent of the way through the buffer, or `None` for
/// `N > 100`.
pub fn percent_line<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    percent: usize,
    curswant: usize,
) -> Option<Pos> {
    if percent > 100 {
        return None;
    }
    let lines = buf.line_count().max(1);
    let line = ((percent * lines).div_ceil(100)).max(1) - 1;
    Some(line_jump(buf, ctx, line, curswant))
}

/// `|`: the character covering display column `count - 1` of `pos`'s line.
pub fn column<B: TextBuffer + ?Sized>(buf: &B, ctx: &HostContext, pos: Pos, count: usize) -> Pos {
    let want = count.saturating_sub(1);
    Pos::new(pos.line, col_for_display_col(buf, ctx, pos.line, want))
}

// ---------------------------------------------------------------------
// Word motions.
// ---------------------------------------------------------------------

/// Vim's `fwd_word()`. Returns the end position and whether it succeeded
/// (`false` only when the very first step had nowhere to go). With `eol`,
/// the last count stops at the end of the line instead of crossing it
/// (the `cw`/`dw` rule), leaving the result on the NUL.
pub(crate) fn fwd_word<B: TextBuffer + ?Sized>(
    t: &Text<'_, B>,
    kw: &Keyword,
    mut pos: Pos,
    count: usize,
    big: bool,
    eol: bool,
) -> (Pos, bool) {
    for remaining in (0..count).rev() {
        let sclass = cls(t, kw, pos, big);
        let last_line = pos.line == t.last_line();
        let i = t.inc(&mut pos);
        if i == -1 || (i >= 1 && last_line) {
            return (pos, false);
        }
        if i >= 1 && eol && remaining == 0 {
            return (pos, true);
        }
        if sclass != 0 {
            while cls(t, kw, pos, big) == sclass {
                let i = t.inc(&mut pos);
                if i == -1 || (i >= 1 && eol && remaining == 0) {
                    return (pos, true);
                }
            }
        }
        while cls(t, kw, pos, big) == 0 {
            if pos.col == 0 && t.is_empty_line(pos.line) {
                break;
            }
            let i = t.inc(&mut pos);
            if i == -1 || (i >= 1 && eol && remaining == 0) {
                return (pos, true);
            }
        }
    }
    (pos, true)
}

/// Vim's `skip_chars()`: steps while the class stays `cclass`; `true` when
/// it ran into the buffer edge.
fn skip_chars<B: TextBuffer + ?Sized>(
    t: &Text<'_, B>,
    kw: &Keyword,
    pos: &mut Pos,
    cclass: u32,
    big: bool,
    forward: bool,
) -> bool {
    while cls(t, kw, *pos, big) == cclass {
        let r = if forward { t.inc(pos) } else { t.dec(pos) };
        if r == -1 {
            return true;
        }
    }
    false
}

/// Vim's `bck_word()`; `stop` makes the first count stop at the start of
/// the current word (used by `iw`'s count extension backwards).
pub(crate) fn bck_word<B: TextBuffer + ?Sized>(
    t: &Text<'_, B>,
    kw: &Keyword,
    mut pos: Pos,
    count: usize,
    big: bool,
    mut stop: bool,
) -> (Pos, bool) {
    for _ in 0..count {
        let sclass = cls(t, kw, pos, big);
        if t.dec(&mut pos) == -1 {
            return (pos, false);
        }
        let mut finished = false;
        if !stop || sclass == cls(t, kw, pos, big) || sclass == 0 {
            while cls(t, kw, pos, big) == 0 {
                if pos.col == 0 && t.is_empty_line(pos.line) {
                    finished = true;
                    break;
                }
                if t.dec(&mut pos) == -1 {
                    return (pos, true);
                }
            }
            if !finished {
                let class = cls(t, kw, pos, big);
                if skip_chars(t, kw, &mut pos, class, big, false) {
                    return (pos, true);
                }
            }
        }
        if !finished {
            t.inc(&mut pos);
        }
        stop = false;
    }
    (pos, true)
}

/// Vim's `end_word()`; `stop` keeps the first count on the end of the
/// current word, `empty` stops on an empty line.
pub(crate) fn end_word<B: TextBuffer + ?Sized>(
    t: &Text<'_, B>,
    kw: &Keyword,
    mut pos: Pos,
    count: usize,
    big: bool,
    mut stop: bool,
    empty: bool,
) -> (Pos, bool) {
    for _ in 0..count {
        let sclass = cls(t, kw, pos, big);
        if t.inc(&mut pos) == -1 {
            return (pos, false);
        }
        let mut finished = false;
        if cls(t, kw, pos, big) == sclass && sclass != 0 {
            if skip_chars(t, kw, &mut pos, sclass, big, true) {
                return (pos, false);
            }
        } else if !stop || sclass == 0 {
            while cls(t, kw, pos, big) == 0 {
                if pos.col == 0 && t.is_empty_line(pos.line) && empty {
                    finished = true;
                    break;
                }
                if t.inc(&mut pos) == -1 {
                    return (pos, false);
                }
            }
            if !finished {
                let class = cls(t, kw, pos, big);
                if skip_chars(t, kw, &mut pos, class, big, true) {
                    return (pos, false);
                }
            }
        }
        if !finished {
            t.dec(&mut pos);
        }
        stop = false;
    }
    (pos, true)
}

/// Vim's `bckend_word()` (`ge`/`gE`).
fn bckend_word<B: TextBuffer + ?Sized>(
    t: &Text<'_, B>,
    kw: &Keyword,
    mut pos: Pos,
    count: usize,
    big: bool,
) -> Pos {
    for _ in 0..count {
        let sclass = cls(t, kw, pos, big);
        if t.dec(&mut pos) == -1 {
            return pos;
        }
        if sclass != 0 {
            while cls(t, kw, pos, big) == sclass {
                if t.dec(&mut pos) == -1 {
                    return pos;
                }
            }
        }
        while cls(t, kw, pos, big) == 0 {
            if pos.col == 0 && t.is_empty_line(pos.line) {
                break;
            }
            if t.dec(&mut pos) == -1 {
                return pos;
            }
        }
    }
    pos
}

/// `w` (`big == false`) / `W`: the start of the `count`-th next word. An
/// empty line counts as a word; at the last word of the buffer the cursor
/// stops on its last character. Returns `pos` itself, unmoved, exactly when
/// there is nowhere left to go (already on the buffer's last character) —
/// the caller's own signal to fail the command (`:h bell-off`).
pub fn word_forward<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    pos: Pos,
    count: usize,
    big: bool,
) -> Pos {
    let t = Text::new(buf);
    let kw = Keyword::parse(&ctx.iskeyword);
    let start = t.clamp(pos);
    let (end, _) = fwd_word(&t, &kw, start, count.max(1), big, false);
    if start < end {
        t.adjust_off_nul(end)
    } else {
        start
    }
}

/// `b` / `B`: the start of the `count`-th previous word. Returns `pos`
/// itself, unmoved, when the buffer's start is reached before the full
/// count completes — the caller's own signal to fail the command (`:h
/// bell-off`).
pub fn word_backward<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    pos: Pos,
    count: usize,
    big: bool,
) -> Pos {
    let t = Text::new(buf);
    let kw = Keyword::parse(&ctx.iskeyword);
    let start = t.clamp(pos);
    let (end, ok) = bck_word(&t, &kw, start, count.max(1), big, false);
    if ok {
        end
    } else {
        start
    }
}

/// `e` / `E`: the end of the `count`-th word forward (the current one when
/// the cursor is inside it but not on its last character). Returns `pos`
/// itself, unmoved, when already on the buffer's last character — the
/// caller's own signal to fail the command (`:h bell-off`).
pub fn word_end<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    pos: Pos,
    count: usize,
    big: bool,
) -> Pos {
    let t = Text::new(buf);
    let kw = Keyword::parse(&ctx.iskeyword);
    let start = t.clamp(pos);
    let (end, _) = end_word(&t, &kw, start, count.max(1), big, false, false);
    if start < end {
        t.adjust_off_nul(end)
    } else {
        start
    }
}

/// `ge` / `gE`: the end of the `count`-th previous word. An empty line
/// counts as a word. Returns `pos` itself, unmoved, when the buffer's
/// start is reached before the full count completes — the caller's own
/// signal to fail the command (`:h bell-off`).
pub fn word_end_backward<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    pos: Pos,
    count: usize,
    big: bool,
) -> Pos {
    let t = Text::new(buf);
    let kw = Keyword::parse(&ctx.iskeyword);
    let start = t.clamp(pos);
    t.adjust_off_nul(bckend_word(&t, &kw, start, count.max(1), big))
}

// ---------------------------------------------------------------------
// f / F / t / T.
// ---------------------------------------------------------------------

/// Which of `f`/`F`/`t`/`T` a character search is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindKind {
    /// `f`: forward, onto the character.
    Forward,
    /// `F`: backward, onto the character.
    Backward,
    /// `t`: forward, stopping just before the character.
    TillForward,
    /// `T`: backward, stopping just after the character.
    TillBackward,
}

impl FindKind {
    /// The kind for one of the keys `f`, `F`, `t`, `T`.
    pub fn from_key(c: char) -> Option<Self> {
        match c {
            'f' => Some(Self::Forward),
            'F' => Some(Self::Backward),
            't' => Some(Self::TillForward),
            'T' => Some(Self::TillBackward),
            _ => None,
        }
    }

    /// The same search in the opposite direction — what `,` repeats.
    pub fn reversed(self) -> Self {
        match self {
            Self::Forward => Self::Backward,
            Self::Backward => Self::Forward,
            Self::TillForward => Self::TillBackward,
            Self::TillBackward => Self::TillForward,
        }
    }

    fn is_forward(self) -> bool {
        matches!(self, Self::Forward | Self::TillForward)
    }

    fn is_till(self) -> bool {
        matches!(self, Self::TillForward | Self::TillBackward)
    }
}

/// `f`/`F`/`t`/`T` `target`, `count` times, within `pos`'s line — Vim's
/// `searchc()`. `None` when there aren't `count` occurrences.
///
/// `repeat` is `true` for `;`/`,`: a repeated `t`/`T` with a count of 1
/// skips an occurrence right next to the cursor, so the repeat moves
/// instead of re-finding the character it is already stopped before (Vim's
/// default, without `;` in `'cpoptions'`).
pub fn find_char<B: TextBuffer + ?Sized>(
    buf: &B,
    pos: Pos,
    kind: FindKind,
    target: char,
    count: usize,
    repeat: bool,
) -> Option<Pos> {
    let t = Text::new(buf);
    let forward = kind.is_forward();
    let mut stop = !(repeat && kind.is_till() && count <= 1);
    t.with_line(pos.line, |chars| {
        let mut col = pos.col.min(chars.len()) as isize;
        for _ in 0..count.max(1) {
            loop {
                col += if forward { 1 } else { -1 };
                if col < 0 || col as usize >= chars.len() {
                    return None;
                }
                if chars[col as usize] == target && stop {
                    break;
                }
                stop = true;
            }
        }
        if kind.is_till() {
            col -= if forward { 1 } else { -1 };
        }
        Some(Pos::new(pos.line, col as usize))
    })
}

// ---------------------------------------------------------------------
// % bracket matching.
// ---------------------------------------------------------------------

const PAIRS: &[(char, char)] = &[('(', ')'), ('{', '}'), ('[', ']')];

/// `(open, close, is_open)` when `c` is one of the `'matchpairs'` brackets.
fn pair_of(c: char) -> Option<(char, char, bool)> {
    PAIRS.iter().find_map(|&(o, cl)| {
        if c == o {
            Some((o, cl, true))
        } else if c == cl {
            Some((o, cl, false))
        } else {
            None
        }
    })
}

/// `%` without a count: from the first bracket at or after the cursor on
/// its line, the bracket matching it. `None` when the line has no bracket
/// from the cursor on, or it has no match.
///
/// Like Vim's `findmatchlimit()` (`'cpoptions'` without `%`), a bracket
/// inside a double-quoted string doesn't pair with one outside it, quotes
/// only count on a line with an even number of them, character literals
/// like `'('` are skipped, and a backslash-escaped bracket only pairs with
/// another escaped one.
pub fn match_pair<B: TextBuffer + ?Sized>(buf: &B, pos: Pos) -> Option<Pos> {
    let t = Text::new(buf);
    let pos = t.clamp(pos);
    let start_col = t.with_line(pos.line, |chars| {
        (pos.col..chars.len()).find(|&c| pair_of(chars[c]).is_some())
    })?;
    let start = Pos::new(pos.line, start_col);
    let c = t.char_at(start)?;
    let (open, close, is_open) = pair_of(c)?;
    let (initc, findc) = if is_open {
        (open, close)
    } else {
        (close, open)
    };
    let escaped = t.with_line(start.line, |l| escaped_at(l, start.col));
    find_match(&t, start, initc, findc, !is_open, true, escaped)
}

/// The bracket `findc` closing (or opening, `backwards`) the one at
/// `start`, counting nested `initc`s; only a bracket whose backslash
/// escaping matches `match_escaped` counts. `smart` enables the quote and
/// character-literal handling described on [`match_pair`]; a bracket text
/// object's search turns it off (Vim runs it with `%` in `'cpoptions'`).
pub(crate) fn find_match<B: TextBuffer + ?Sized>(
    t: &Text<'_, B>,
    start: Pos,
    initc: char,
    findc: char,
    backwards: bool,
    smart: bool,
    match_escaped: bool,
) -> Option<Pos> {
    let mut pos = start;
    let mut count = 0usize;
    let mut inquote = false;
    let mut line_quotes: Option<(usize, bool)> = None;
    loop {
        // Step one character, crossing lines through their NUL.
        if backwards {
            if pos.col == 0 {
                if pos.line == 0 {
                    return None;
                }
                pos.line -= 1;
                pos.col = t.line_len(pos.line);
            } else {
                pos.col -= 1;
            }
        } else {
            let len = t.line_len(pos.line);
            if pos.col >= len {
                if pos.line >= t.last_line() {
                    return None;
                }
                pos.line += 1;
                pos.col = 0;
            } else {
                pos.col += 1;
            }
        }
        if line_quotes.is_none_or(|(l, _)| l != pos.line) {
            let even = t.with_line(pos.line, count_quotes_even);
            line_quotes = Some((pos.line, smart && even));
        }
        let do_quotes = line_quotes.is_some_and(|(_, d)| d);
        let found = t.with_line(pos.line, |line| {
            let Some(&c) = line.get(pos.col) else {
                // At end of line, reset the quote state.
                inquote = false;
                return Step::Continue;
            };
            match c {
                '"' if do_quotes => {
                    if !escaped_at(line, pos.col) {
                        inquote = !inquote;
                    }
                    return Step::Continue;
                }
                '\'' if smart && initc != '\'' && findc != '\'' => {
                    if backwards {
                        if pos.col > 1 {
                            if line[pos.col - 2] == '\'' {
                                return Step::Skip(2);
                            }
                            if pos.col > 2 && line[pos.col - 2] == '\\' && line[pos.col - 3] == '\''
                            {
                                return Step::Skip(3);
                            }
                        }
                    } else if pos.col + 1 < line.len() {
                        if line[pos.col + 1] == '\\'
                            && pos.col + 3 < line.len()
                            && line[pos.col + 3] == '\''
                        {
                            return Step::Skip(3);
                        }
                        if pos.col + 2 < line.len() && line[pos.col + 2] == '\'' {
                            return Step::Skip(2);
                        }
                    }
                }
                _ => {}
            }
            if !inquote && (c == initc || c == findc) && escaped_at(line, pos.col) == match_escaped
            {
                if c == initc {
                    count += 1;
                } else if count == 0 {
                    return Step::Found;
                } else {
                    count -= 1;
                }
            }
            Step::Continue
        });
        match found {
            Step::Found => return Some(pos),
            Step::Skip(n) => {
                if backwards {
                    pos.col -= n;
                } else {
                    pos.col += n;
                }
            }
            Step::Continue => {}
        }
    }
}

/// `])`/`]}` (`backward = false`) or `[(`/`[{` (`backward = true`): the
/// `count`-th unmatched `open` bracket searching backward, or unmatched
/// `close` bracket searching forward, from `pos` — unlike [`match_pair`],
/// the cursor need not be on a bracket itself. Shares [`find_match`]'s
/// escaped-bracket and smart-quote handling.
pub fn unmatched_bracket<B: TextBuffer + ?Sized>(
    buf: &B,
    pos: Pos,
    open: char,
    close: char,
    count: usize,
    backward: bool,
) -> Option<Pos> {
    let t = Text::new(buf);
    let mut pos = t.clamp(pos);
    let (initc, findc) = if backward {
        (close, open)
    } else {
        (open, close)
    };
    for _ in 0..count.max(1) {
        pos = find_match(&t, pos, initc, findc, backward, true, false)?;
    }
    Some(pos)
}

/// `]m` (`forward`) / `[m`: the `count`-th next/previous method start — a
/// `{` that isn't already open at `pos` (`:h ]m`). A `{` already open when
/// the scan starts (one whose matching `}` lies ahead of/behind `pos`)
/// counts as entered rather than as a match, so starting inside a method
/// body lands on the *next* method's own `{`, not the current one's.
/// `None` when fewer than `count` remain before the buffer's end.
pub fn method_start<B: TextBuffer + ?Sized>(
    buf: &B,
    pos: Pos,
    count: usize,
    forward: bool,
) -> Option<Pos> {
    let t = Text::new(buf);
    let mut cur = t.clamp(pos);
    let mut remaining = count.max(1);
    let mut depth: i32 = 0;
    loop {
        let step = if forward {
            t.inc(&mut cur)
        } else {
            t.dec(&mut cur)
        };
        if step == -1 {
            return None;
        }
        let Some(c) = t.char_at(cur) else { continue };
        if forward {
            match c {
                '{' if depth == 0 => {
                    remaining -= 1;
                    if remaining == 0 {
                        return Some(cur);
                    }
                    depth += 1;
                }
                '{' => depth += 1,
                '}' if depth > 0 => depth -= 1,
                _ => {}
            }
        } else {
            match c {
                '}' => depth += 1,
                '{' if depth == 0 => {
                    remaining -= 1;
                    if remaining == 0 {
                        return Some(cur);
                    }
                }
                '{' => depth -= 1,
                _ => {}
            }
        }
    }
}

/// Whether the character at `col` is preceded by an odd number of
/// backslashes.
fn escaped_at(line: &[char], col: usize) -> bool {
    line[..col.min(line.len())]
        .iter()
        .rev()
        .take_while(|&&c| c == '\\')
        .count()
        % 2
        == 1
}

enum Step {
    Continue,
    Skip(usize),
    Found,
}

/// Whether `line` holds an even number of double quotes, skipping `\"`
/// escapes and `'"'` character literals — when Vim's `%` honours quotes.
fn count_quotes_even(line: &[char]) -> bool {
    let mut n = 0;
    let mut i = 0;
    while i < line.len() {
        if line[i] == '"' && (i == 0 || line[i - 1] != '\'' || line.get(i + 1) != Some(&'\'')) {
            n += 1;
        }
        if line[i] == '\\' && i + 1 < line.len() {
            i += 1;
        }
        i += 1;
    }
    n % 2 == 0
}

// ---------------------------------------------------------------------
// Sentences and paragraphs.
// ---------------------------------------------------------------------

/// The `'paragraphs'` default: nroff macros that start a paragraph.
const PARA_MACROS: &str = "IPLPPPQPP TPHPLIPpLpItpplpipbp";
/// The `'sections'` default: nroff macros that start a section.
const SECT_MACROS: &str = "SHNHH HUnhsh";

/// Whether the two characters after a leading `.` name one of `macros`'s
/// two-character entries (a space in an entry matches the line ending
/// there) — Vim's `inmacro()`.
fn in_macro(macros: &str, rest: &[char]) -> bool {
    let m: Vec<char> = macros.chars().collect();
    let s0 = rest.first().copied();
    let s1 = if s0.is_some() {
        rest.get(1).copied()
    } else {
        None
    };
    m.chunks(2).any(|pair| {
        let m0 = pair[0];
        let m1 = pair.get(1).copied();
        let first = Some(m0) == s0 || (m0 == ' ' && s0.is_none_or(|c| c == ' '));
        let second = (m1.is_some() && m1 == s1)
            || (m1.is_none_or(|c| c == ' ') && (s0.is_none() || s1.is_none() || s1 == Some(' ')));
        first && second
    })
}

/// Vim's `startPS(lnum, NUL, FALSE)`: `line` is empty, a form feed, or an
/// nroff paragraph/section macro — where `{`/`}`/`(`/`)` stop.
pub(crate) fn starts_para<B: TextBuffer + ?Sized>(t: &Text<'_, B>, line: usize) -> bool {
    t.with_line(line, |l| match l.first() {
        None | Some('\u{c}') => true,
        Some('.') => in_macro(SECT_MACROS, &l[1..]) || in_macro(PARA_MACROS, &l[1..]),
        _ => false,
    })
}

/// Vim's `findsent()`: `count` sentences forward or backward from `pos`.
/// `None` when it runs out of buffer before `count` is satisfied.
pub(crate) fn findsent<B: TextBuffer + ?Sized>(
    t: &Text<'_, B>,
    mut pos: Pos,
    forward: bool,
    count: usize,
) -> Option<Pos> {
    let step = |p: &mut Pos| if forward { t.incl(p) } else { t.decl(p) };
    for remaining in (0..count).rev() {
        let mut noskip = false;
        'found: {
            if t.char_at(pos).is_none() {
                // On an empty line: skip to a non-empty one.
                loop {
                    if step(&mut pos) == -1 {
                        break;
                    }
                    if t.char_at(pos).is_some() {
                        break;
                    }
                }
                if forward {
                    break 'found;
                }
            } else if forward && pos.col == 0 && starts_para(t, pos.line) {
                if pos.line == t.last_line() {
                    return None;
                }
                pos.line += 1;
                break 'found;
            } else if !forward {
                t.decl(&mut pos);
            }

            // Go back to the previous non-white non-punctuation character.
            let mut found_dot = false;
            while let Some(c) = t
                .char_at(pos)
                .filter(|&c| is_white(c) || ".!?)]\"'".contains(c))
            {
                let mut tpos = pos;
                if t.decl(&mut tpos) == -1 || (t.is_empty_line(tpos.line) && forward) {
                    break;
                }
                if found_dot {
                    break;
                }
                if ".!?".contains(c) {
                    found_dot = true;
                }
                if ")]\"'".contains(c) && t.char_at(tpos).is_none_or(|p| !".!?)]\"'".contains(p)) {
                    break;
                }
                t.decl(&mut pos);
            }

            // Find the end of the sentence.
            let startlnum = pos.line;
            loop {
                let c = t.char_at(pos);
                if c.is_none() || (pos.col == 0 && starts_para(t, pos.line)) {
                    if !forward && pos.line != startlnum {
                        pos.line += 1;
                        pos.col = 0;
                    }
                    break;
                }
                if matches!(c, Some('.' | '!' | '?')) {
                    let mut tpos = pos;
                    let mut r;
                    loop {
                        r = t.inc(&mut tpos);
                        if r == -1 {
                            break;
                        }
                        if !t.char_at(tpos).is_some_and(|c| ")]\"'".contains(c)) {
                            break;
                        }
                    }
                    let next = t.char_at(tpos);
                    if r == -1 || next.is_none() || next.is_some_and(is_white) {
                        pos = tpos;
                        if t.char_at(pos).is_none() {
                            t.inc(&mut pos);
                        }
                        break;
                    }
                }
                if step(&mut pos) == -1 {
                    if remaining > 0 {
                        return None;
                    }
                    noskip = true;
                    break;
                }
            }
        }
        // Skip white space.
        while !noskip && t.char_at(pos).is_some_and(is_white) {
            if t.incl(&mut pos) == -1 {
                break;
            }
        }
    }
    Some(pos)
}

/// `)` (`forward`) / `(`: the start of the `count`-th next/previous
/// sentence. A sentence ends at `.`, `!` or `?` followed (after any closing
/// `)`, `]`, `"`, `'`) by the end of the line or a space or tab; an empty
/// line (paragraph boundary) is a sentence of its own.
pub fn sentence<B: TextBuffer + ?Sized>(
    buf: &B,
    pos: Pos,
    count: usize,
    forward: bool,
) -> Option<Pos> {
    let t = Text::new(buf);
    let pos = findsent(&t, t.clamp(pos), forward, count.max(1))?;
    Some(t.adjust_off_nul(pos))
}

/// `}` (`forward`) / `{`: `count` paragraphs forward or backward — the next
/// empty line (or nroff paragraph/section macro), or the end/start of the
/// buffer. A line holding only blanks is *not* a boundary. `None` when
/// fewer than `count` paragraphs remain.
pub fn paragraph<B: TextBuffer + ?Sized>(
    buf: &B,
    pos: Pos,
    count: usize,
    forward: bool,
) -> Option<Pos> {
    let t = Text::new(buf);
    let last = t.last_line();
    let mut curr = pos.line.min(last);
    for remaining in (0..count.max(1)).rev() {
        let mut did_skip = false;
        let mut first = true;
        loop {
            if !t.is_empty_line(curr) {
                did_skip = true;
            }
            if !first && did_skip && starts_para(&t, curr) {
                break;
            }
            first = false;
            let next = if forward {
                (curr < last).then_some(curr + 1)
            } else {
                curr.checked_sub(1)
            };
            match next {
                Some(n) => curr = n,
                None => {
                    if remaining > 0 {
                        return None;
                    }
                    break;
                }
            }
        }
    }
    let col = if curr == last && forward {
        // No trailing blank line closes the last paragraph: land one past
        // its last character (`:h exclusive`), same as every other
        // exclusive motion that runs off the end of the buffer — `d}`/`c}`
        // then still take that last character. A plain (non-operator)
        // landing clamps this back onto the buffer with
        // `operator::clamp_cursor_col`, same as `crate::search`'s own
        // landing positions.
        t.line_len(curr)
    } else {
        0
    };
    Some(Pos::new(curr, col))
}

/// Whether `line` starts a section (`:h [[`): a `{` in the first column, or
/// the same nroff section macro [`starts_para`] recognises — but not a
/// blank line, which only bounds a paragraph.
fn starts_section<B: TextBuffer + ?Sized>(t: &Text<'_, B>, line: usize) -> bool {
    t.with_line(line, |l| match l.first() {
        Some('{') => true,
        Some('.') => in_macro(SECT_MACROS, &l[1..]),
        _ => false,
    })
}

/// `]]` (`forward`) / `[[`: `count` sections forward or backward — the
/// next/previous line starting with `{` in the first column, or an nroff
/// section macro (`:h 'sections'`). Runs to the end/start of the buffer
/// when fewer than `count` sections remain, landing one past the last
/// line's last character going forward (same end-of-buffer convention as
/// [`paragraph`]) or on the first line going backward.
pub fn section<B: TextBuffer + ?Sized>(
    buf: &B,
    pos: Pos,
    count: usize,
    forward: bool,
) -> Option<Pos> {
    let t = Text::new(buf);
    let last = t.last_line();
    let mut curr = pos.line.min(last);
    let mut ran_off_the_end = false;
    for remaining in (0..count.max(1)).rev() {
        ran_off_the_end = false;
        loop {
            let next = if forward {
                (curr < last).then_some(curr + 1)
            } else {
                curr.checked_sub(1)
            };
            match next {
                Some(n) => curr = n,
                None => {
                    if remaining > 0 {
                        return None;
                    }
                    ran_off_the_end = true;
                    break;
                }
            }
            if starts_section(&t, curr) {
                break;
            }
        }
    }
    let col = if forward && ran_off_the_end {
        t.line_len(curr)
    } else {
        0
    };
    Some(Pos::new(curr, col))
}

#[cfg(test)]
mod tests {
    use super::*;
    use quadraui_text::VecBuffer;

    fn ctx() -> HostContext {
        HostContext::default()
    }

    fn p(line: usize, col: usize) -> Pos {
        Pos::new(line, col)
    }

    /// Vim's `vim_iswordc()`.
    fn is_word(kw: &Keyword, c: char) -> bool {
        utf_class(c, kw) >= 2
    }

    #[test]
    fn iskeyword_parses_ranges_alpha_and_exclusions() {
        let kw = Keyword::parse("@,48-57,_,192-255");
        assert!(is_word(&kw, 'a') && is_word(&kw, 'Z') && is_word(&kw, '5'));
        assert!(is_word(&kw, '_') && is_word(&kw, 'é'));
        assert!(!is_word(&kw, '-') && !is_word(&kw, '.'));
        let kw = Keyword::parse("@,48-57,_,192-255,-");
        assert!(is_word(&kw, '-'));
        let kw = Keyword::parse("@,^a");
        assert!(!is_word(&kw, 'a') && is_word(&kw, 'b'));
        let kw = Keyword::parse("@-@");
        assert!(is_word(&kw, '@') && !is_word(&kw, 'a'));
    }

    #[test]
    fn regex_class_bodies_match_the_same_characters_contains_does() {
        use regex::Regex;

        let kw = Keyword::parse("@,48-57,_,192-255,-");
        let (class, class_no_digits) = kw.regex_class_bodies();
        let re = Regex::new(&format!("^[{class}]+$")).unwrap();
        let re_no_digits = Regex::new(&format!("^[{class_no_digits}]+$")).unwrap();

        assert!(re.is_match("abcZ_5-é"));
        assert!(!re.is_match("."));
        // `\K` excludes digits even though `contains` (and so `\k`) keeps
        // them.
        assert!(is_word(&kw, '5') && !re_no_digits.is_match("5"));
        assert!(re_no_digits.is_match("a"));
    }

    #[test]
    fn w_b_e_ge_over_punctuation_and_lines() {
        let buf = VecBuffer::from_text("foo.bar baz\n\nqux");
        let c = ctx();
        assert_eq!(word_forward(&buf, &c, p(0, 0), 1, false), p(0, 3));
        assert_eq!(word_forward(&buf, &c, p(0, 0), 3, false), p(0, 8));
        // An empty line is a word of its own.
        assert_eq!(word_forward(&buf, &c, p(0, 8), 1, false), p(1, 0));
        assert_eq!(word_forward(&buf, &c, p(0, 0), 1, true), p(0, 8));
        assert_eq!(word_backward(&buf, &c, p(2, 0), 1, false), p(1, 0));
        assert_eq!(word_backward(&buf, &c, p(0, 8), 2, false), p(0, 3));
        assert_eq!(word_end(&buf, &c, p(0, 0), 1, false), p(0, 2));
        assert_eq!(word_end(&buf, &c, p(0, 0), 1, true), p(0, 6));
        assert_eq!(word_end_backward(&buf, &c, p(2, 0), 1, false), p(1, 0));
        assert_eq!(word_end_backward(&buf, &c, p(0, 8), 1, false), p(0, 6));
    }

    #[test]
    fn w_on_last_word_stops_on_its_last_char() {
        let buf = VecBuffer::from_text("foo bar");
        assert_eq!(word_forward(&buf, &ctx(), p(0, 4), 1, false), p(0, 6));
        assert_eq!(word_forward(&buf, &ctx(), p(0, 6), 1, false), p(0, 6));
    }

    #[test]
    fn w_at_the_buffers_last_word_sets_command_failed() {
        use crate::engine::VimEngine;
        use quadraui_text::Key;

        let mut buf = VecBuffer::from_text("foo bar");
        let ctx = ctx();
        let mut engine = VimEngine::new();
        // "foo" -> "bar"'s start, then "bar"'s start -> its last char: both
        // real moves, not failures.
        engine.handle_key(&mut buf, &ctx, Key::Char('w'));
        assert!(!engine.command_failed);
        engine.handle_key(&mut buf, &ctx, Key::Char('w'));
        assert!(!engine.command_failed);
        // Nowhere left to go: Vim's own bell-on-failure, read back by a
        // macro replay (`crate::macros::play`) to abort right here instead
        // of running one step past the buffer's last character.
        engine.handle_key(&mut buf, &ctx, Key::Char('w'));
        assert!(engine.command_failed);
    }

    #[test]
    fn recursive_macro_over_w_stops_exactly_where_neovim_does() {
        // `qqxw@qq@q` (`:h recursive-macro`): deletes the char under the
        // cursor and steps a word forward, recursing into itself, until a
        // `w` can't move any further — Neovim's own bell-on-failure aborts
        // that invocation (and every pending one above it) right there,
        // one `x` short of running off the buffer's last character.
        use crate::engine::VimEngine;
        use crate::register::EngineRegisters;
        use quadraui_text::Key;

        let mut buf = VecBuffer::from_text("aa bb cc");
        let ctx = ctx();
        let mut engine = VimEngine::new();
        let mut reg = EngineRegisters::default();
        for c in "qqxw@qq@q".chars() {
            engine.handle_key_mod_with_registers(
                &mut buf,
                &ctx,
                &mut reg,
                Key::Char(c),
                Default::default(),
            );
        }
        // Without this abort signal, the recursion never stops failing to
        // move far enough to cancel itself and instead keeps going until
        // `MAX_MACRO_RECURSION` cuts it off, deleting the whole buffer —
        // `w`'s own bell-on-failure at "c"'s last character is what stops
        // it exactly one `x` short of that, matching Neovim.
        assert_eq!(buf.text(), "a b c");
    }

    #[test]
    fn word_motions_stop_where_the_script_changes() {
        let buf = VecBuffer::from_text("abc日本語def");
        assert_eq!(word_forward(&buf, &ctx(), p(0, 0), 1, false), p(0, 3));
        assert_eq!(word_forward(&buf, &ctx(), p(0, 3), 1, false), p(0, 6));
        assert_eq!(word_end(&buf, &ctx(), p(0, 0), 1, false), p(0, 2));
    }

    #[test]
    fn curswant_is_a_display_column() {
        let c = HostContext {
            tabstop: 4,
            ..ctx()
        };
        let buf = VecBuffer::from_text("\tx\nabcdefg\n日本語x");
        // Cursor on 'x' after a tab sits at display column 4.
        assert_eq!(display_col(&buf, &c, p(0, 1)), 4);
        // On the tab itself it's the tab's last cell.
        assert_eq!(display_col(&buf, &c, p(0, 0)), 3);
        assert_eq!(vertical(&buf, &c, p(0, 1), 4, 1, true), Some(p(1, 4)));
        // Wide characters are two cells: display column 4 is '語'.
        assert_eq!(vertical(&buf, &c, p(1, 4), 4, 1, true), Some(p(2, 2)));
        assert_eq!(display_col(&buf, &c, p(2, 3)), 6);
        assert_eq!(vertical(&buf, &c, p(2, 3), 6, 1, false), Some(p(1, 6)));
        // Past the end clamps to the last character; can't move past the top.
        assert_eq!(
            vertical(&buf, &c, p(2, 0), CURSWANT_EOL, 2, false),
            Some(p(0, 1))
        );
        assert_eq!(vertical(&buf, &c, p(0, 0), 0, 1, false), None);
    }

    #[test]
    fn line_positions() {
        let buf = VecBuffer::from_text("  foo bar  \n\t\n");
        assert_eq!(first_non_blank(&buf, 0), p(0, 2));
        assert_eq!(first_non_blank(&buf, 1), p(1, 0));
        assert_eq!(line_end(&buf, p(0, 0), 1), Some(p(0, 10)));
        assert_eq!(line_end(&buf, p(0, 0), 2), Some(p(1, 0)));
        assert_eq!(last_non_blank(&buf, p(0, 0), 1), Some(p(0, 8)));
        assert_eq!(column(&buf, &ctx(), p(0, 0), 4), p(0, 3));
        assert_eq!(column(&buf, &ctx(), p(0, 0), 99), p(0, 10));
    }

    #[test]
    fn gg_and_g_honour_startofline() {
        let buf = VecBuffer::from_text("  a\nb\n    cdef");
        let sol = HostContext {
            startofline: true,
            ..ctx()
        };
        let nosol = HostContext {
            startofline: false,
            ..ctx()
        };
        assert_eq!(goto_line(&buf, &sol, None, true, 3), p(2, 4));
        assert_eq!(goto_line(&buf, &nosol, None, true, 1), p(2, 1));
        assert_eq!(goto_line(&buf, &sol, Some(1), true, 0), p(0, 2));
        assert_eq!(goto_line(&buf, &sol, Some(99), false, 0), p(2, 4));
        assert_eq!(percent_line(&buf, &sol, 50, 0), Some(p(1, 0)));
        assert_eq!(percent_line(&buf, &sol, 101, 0), None);
    }

    #[test]
    fn find_char_and_till_with_counts_and_repeat() {
        let buf = VecBuffer::from_text("a,b,c,d");
        let at = p(0, 0);
        assert_eq!(
            find_char(&buf, at, FindKind::Forward, ',', 1, false),
            Some(p(0, 1))
        );
        assert_eq!(
            find_char(&buf, at, FindKind::Forward, ',', 2, false),
            Some(p(0, 3))
        );
        assert_eq!(
            find_char(&buf, at, FindKind::TillForward, ',', 1, false),
            Some(p(0, 0))
        );
        // A repeated `t` skips the adjacent match.
        assert_eq!(
            find_char(&buf, at, FindKind::TillForward, ',', 1, true),
            Some(p(0, 2))
        );
        assert_eq!(
            find_char(&buf, p(0, 6), FindKind::Backward, ',', 1, false),
            Some(p(0, 5))
        );
        assert_eq!(
            find_char(&buf, p(0, 6), FindKind::TillBackward, 'a', 1, false),
            Some(p(0, 1))
        );
        assert_eq!(find_char(&buf, at, FindKind::Forward, 'z', 1, false), None);
        assert_eq!(find_char(&buf, at, FindKind::Forward, ',', 4, false), None);
    }

    #[test]
    fn percent_matches_brackets_across_lines_and_skips_quotes() {
        let buf = VecBuffer::from_text("f(a, [b], \")\") {\n  x\n}");
        assert_eq!(match_pair(&buf, p(0, 0)), Some(p(0, 13)));
        assert_eq!(match_pair(&buf, p(0, 13)), Some(p(0, 1)));
        assert_eq!(match_pair(&buf, p(0, 5)), Some(p(0, 7)));
        assert_eq!(match_pair(&buf, p(0, 15)), Some(p(2, 0)));
        assert_eq!(match_pair(&buf, p(2, 0)), Some(p(0, 15)));
        assert_eq!(match_pair(&buf, p(1, 0)), None);
        let buf = VecBuffer::from_text("if c == '(' { x }");
        assert_eq!(match_pair(&buf, p(0, 12)), Some(p(0, 16)));
    }

    #[test]
    fn sentences() {
        let buf = VecBuffer::from_text("One. Two!  Three? \"Four.\" Five\n\nSix.");
        assert_eq!(sentence(&buf, p(0, 0), 1, true), Some(p(0, 5)));
        assert_eq!(sentence(&buf, p(0, 0), 2, true), Some(p(0, 11)));
        assert_eq!(sentence(&buf, p(0, 11), 1, true), Some(p(0, 18)));
        assert_eq!(sentence(&buf, p(0, 18), 1, true), Some(p(0, 26)));
        assert_eq!(sentence(&buf, p(0, 26), 1, true), Some(p(1, 0)));
        assert_eq!(sentence(&buf, p(0, 13), 1, false), Some(p(0, 11)));
        assert_eq!(sentence(&buf, p(0, 11), 1, false), Some(p(0, 5)));
        assert_eq!(sentence(&buf, p(2, 0), 1, false), Some(p(1, 0)));
    }

    #[test]
    fn paragraphs() {
        let buf = VecBuffer::from_text("a\nb\n\nc\n  \nd\n\n\ne");
        assert_eq!(paragraph(&buf, p(0, 0), 1, true), Some(p(2, 0)));
        // A blanks-only line isn't a boundary.
        assert_eq!(paragraph(&buf, p(2, 0), 1, true), Some(p(6, 0)));
        // The last paragraph has no closing blank line: lands one past
        // its last character so an operator (`d}`/`c}`) still takes it.
        assert_eq!(paragraph(&buf, p(6, 0), 1, true), Some(p(8, 1)));
        assert_eq!(paragraph(&buf, p(0, 0), 9, true), None);
        assert_eq!(paragraph(&buf, p(8, 0), 1, false), Some(p(7, 0)));
        assert_eq!(paragraph(&buf, p(1, 0), 1, false), Some(p(0, 0)));
    }

    #[test]
    fn percent_sentence_and_paragraph_set_command_failed_on_no_match() {
        use crate::engine::VimEngine;
        use quadraui_text::Key;

        // `%` with no bracket under the cursor.
        let mut buf = VecBuffer::from_text("abc");
        let ctx = ctx();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('%'));
        assert!(engine.command_failed);

        // `2)`: only one sentence in the buffer, so a second one fails.
        let mut buf = VecBuffer::from_text("One");
        let mut engine = VimEngine::new();
        for c in "2)".chars() {
            engine.handle_key(&mut buf, &ctx, Key::Char(c));
        }
        assert!(engine.command_failed);

        // `9}`: fewer than 9 paragraphs in the buffer.
        let mut buf = VecBuffer::from_text("a\nb\n\nc");
        let mut engine = VimEngine::new();
        for c in "9}".chars() {
            engine.handle_key(&mut buf, &ctx, Key::Char(c));
        }
        assert!(engine.command_failed);
    }

    fn wrapped_ctx(width: usize) -> HostContext {
        HostContext {
            window_width: width,
            wrap: true,
            ..HostContext::default()
        }
    }

    #[test]
    fn wrap_segments_hard_breaks_and_linebreak_backs_up_to_a_word_boundary() {
        assert_eq!(wrap_segments("helloworld", 5, false), vec![(0, 5), (5, 10)]);
        assert_eq!(wrap_segments("hello world", 8, true), vec![(0, 6), (6, 11)]);
        assert_eq!(wrap_segments("", 8, false), vec![(0, 0)]);
    }

    #[test]
    fn screen_vertical_steps_through_segments_before_the_next_line() {
        // Line 0 wraps into (0,10),(10,20); line 1 is one screen line.
        let buf = VecBuffer::from_text("aaaaaaaaaabbbbbbbbbb\nshort");
        let ctx = wrapped_ctx(10);
        let (to, want) = screen_vertical(&buf, &ctx, p(0, 3), 3, 1, true).unwrap();
        assert_eq!((to, want), (p(0, 13), 13));
        let (to, want) = screen_vertical(&buf, &ctx, to, want, 1, true).unwrap();
        assert_eq!((to, want), (p(1, 3), 3));
        assert!(screen_vertical(&buf, &ctx, to, want, 1, true).is_none());
        let (to, _) = screen_vertical(&buf, &ctx, to, want, 1, false).unwrap();
        assert_eq!(to, p(0, 13));
        let (to, _) = screen_vertical(&buf, &ctx, to, 13, 5, false).unwrap();
        assert_eq!(to, p(0, 3));
    }

    #[test]
    fn screen_vertical_without_wrap_moves_by_buffer_line() {
        let buf = VecBuffer::from_text("aaaaaaaaaabbbbbbbbbb\nshort");
        let mut ctx = wrapped_ctx(10);
        ctx.wrap = false;
        let (to, _) = screen_vertical(&buf, &ctx, p(0, 13), 13, 1, true).unwrap();
        assert_eq!(to, p(1, 4));
    }

    #[test]
    fn screen_line_motions_work_on_the_cursors_segment() {
        let buf = VecBuffer::from_text("aaaaaaaaaa   bbbbbbb");
        let ctx = wrapped_ctx(10);
        assert_eq!(screen_line_start(&buf, &ctx, p(0, 15)), p(0, 10));
        assert_eq!(screen_line_first_non_blank(&buf, &ctx, p(0, 15)), p(0, 13));
        assert_eq!(screen_line_end(&buf, &ctx, p(0, 3), 1), Some(p(0, 9)));
        assert_eq!(screen_line_end(&buf, &ctx, p(0, 3), 2), Some(p(0, 19)));
        assert_eq!(screen_line_end(&buf, &ctx, p(0, 13), 2), None);
        assert_eq!(screen_line_middle(&buf, &ctx, p(0, 12)), p(0, 15));
        assert_eq!(line_text_percent(&buf, &ctx, p(0, 0), 50), p(0, 10));
        assert_eq!(line_text_percent(&buf, &ctx, p(0, 0), 100), p(0, 19));
    }

    #[test]
    fn byte_offset_counts_line_breaks_and_clamps_past_the_end() {
        let buf = VecBuffer::from_text("ab\ncd");
        assert_eq!(byte_offset(&buf, 1), p(0, 0));
        assert_eq!(byte_offset(&buf, 3), p(0, 1));
        assert_eq!(byte_offset(&buf, 5), p(1, 1));
        assert_eq!(byte_offset(&buf, 99), p(1, 1));
        let buf = VecBuffer::from_text("éa");
        assert_eq!(byte_offset(&buf, 2), p(0, 0));
        assert_eq!(byte_offset(&buf, 3), p(0, 1));
    }
}
