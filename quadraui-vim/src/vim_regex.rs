//! Vim pattern → Rust `regex` translation.
//!
//! Vim's regular expressions are *not* PCRE and are *not* Rust `regex` syntax:
//! quantifiers are backslash-escaped in the default `magic` mode (`\+`, `\{n,m}`),
//! word boundaries are `\<` / `\>`, the match span can be trimmed with `\zs` /
//! `\ze`, and four different "magic" levels change which punctuation is special.
//!
//! This module is the single translation point.  It is deliberately free of any
//! `Engine` knowledge so it can be unit-tested in isolation — see the tests at
//! the bottom, one per Vim atom.
//!
//! ## `\zs` / `\ze`
//!
//! Rust's `regex` has no look-around, so a trimmed match span is expressed by
//! wrapping the *kept* part in an injected capture group:
//!
//! ```text
//! foo\zsbar    →  (?:foo)(bar)       span = group N
//! foo\zebar    →  (foo)(?:bar)       span = group N
//! a\zsb\zec    →  a(b)c              span = group N
//! ```
//!
//! Injecting a group renumbers the user's own `\(` groups, so
//! [`Translation::group_map`] records the Vim-group → Rust-group mapping that
//! replacement expansion must apply to `\1` … `\9`.
//!
//! ## Look-around (`\@=` / `\@!` / `\@<=` / `\@<!`)
//!
//! Unlike `\zs`/`\ze`, real look-around has a direct target in `fancy_regex`
//! and supports it natively, so it's a syntax rewrite of the atom that was just
//! emitted rather than an engine-level workaround: `\(bar\)\@=` becomes
//! `(?=(bar))` — the inner capturing group is kept so Vim's "groups are numbered
//! by position, look-around or not" rule still holds for `\1`..`\9`.
//!
//! ## Position assertions (`\%23l` / `\%23c` / `\%V`)
//!
//! Neither `regex` nor `fancy_regex` has an "absolute line/column" or
//! "inside this byte range" primitive, so these translate to no regex text
//! at all — they're recorded as [`PosConstraint`]s and applied by
//! [`Compiled`] as a post-match filter, retrying at the next candidate
//! position when a raw engine match fails one.
//!
//! ## Rejection, never fallback
//!
//! A pattern that cannot be translated returns `Err` with a Vim-style message.
//! Callers must surface it — falling back to literal matching is exactly the
//! silent-wrong-answer failure mode that must be removed. `\&` (branch
//! concat) and `\%[...]` (optional sequence) stay in this category: neither
//! `regex` nor `fancy_regex` exposes a primitive they can be translated to.

/// Vim's four "magic" levels (`:h /magic`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Magic {
    /// `\V` — only `\` is special.
    VeryNoMagic,
    /// `\M` — `^` and `$` are special, `.` and `*` are not.
    NoMagic,
    /// `\m` — Vim's default: `. * [] ^ $ ~` special, quantifiers backslashed.
    Magic,
    /// `\v` — "very magic": all ASCII punctuation except `_` is special.
    VeryMagic,
}

/// Inline case override requested by `\c` / `\C` anywhere in the pattern.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CaseOverride {
    /// `\c` — ignore case regardless of `'ignorecase'`.
    Ignore,
    /// `\C` — match case regardless of `'ignorecase'`.
    Match,
}

/// Comparison requested by a `\%Nl` / `\%<Nl` / `\%>Nl` (or `c`) position atom.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cmp {
    /// `\%23l` — line/col equals exactly.
    Eq,
    /// `\%<23l` — line/col is less than.
    Lt,
    /// `\%>23l` — line/col is greater than.
    Gt,
}

/// A zero-width position assertion that can't be expressed inside the
/// translated regex itself (`regex`/`fancy_regex` have no "current absolute
/// line/column" or "inside this byte range" primitive) — recorded here and
/// applied as a post-match filter by [`Compiled`] instead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PosConstraint {
    /// `\%23l` / `\%<23l` / `\%>23l` — 1-indexed line number of the match start.
    Line(Cmp, usize),
    /// `\%23c` / `\%<23c` / `\%>23c` — 1-indexed byte column of the match start.
    Col(Cmp, usize),
    /// `\%V` — the match start must fall inside the last Visual selection,
    /// supplied to `compile` as a byte range.
    Visual,
}

/// The result of translating one Vim pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Translation {
    /// Rust `regex` source, without any inline flags.
    pub regex: String,
    /// `\c` / `\C` seen in the pattern, if any.
    pub case_override: Option<CaseOverride>,
    /// Capture-group index holding the reported match span when `\zs` / `\ze`
    /// trimmed it, or `None` when the whole match is the span.
    pub span_group: Option<usize>,
    /// `group_map[n]` is the Rust group number for the Vim group `\n`
    /// (index 0 unused). Only differs from identity when `\zs` / `\ze` injected
    /// a group ahead of a user group.
    pub group_map: Vec<usize>,
    /// `true` if the pattern contains a `\1`..`\9` backreference, which
    /// `regex`'s linear-time automaton cannot execute — such a pattern must
    /// be compiled with `fancy_regex` instead.
    pub has_backref: bool,
    /// `true` if the pattern contains `\@=` / `\@!` / `\@<=` / `\@<!`
    /// look-around, which also requires `fancy_regex`.
    pub has_lookaround: bool,
    /// Zero-width position assertions (`\%23l`, `\%23c`, `\%V`) that must be
    /// applied as a post-match filter — see [`PosConstraint`].
    pub pos_constraints: Vec<PosConstraint>,
    /// `true` if translating this pattern emitted an atom that can actually
    /// consume an embedded `\n` — see [`Compiled::spans_lines`], which this
    /// feeds directly.
    pub spans_lines: bool,
}

impl Translation {
    /// Total number of capture groups in the translated regex.
    pub fn group_count(&self) -> usize {
        self.group_map.len().saturating_sub(1) + usize::from(self.span_group.is_some())
    }
}

/// Does `pat` contain an uppercase character that should defeat `'smartcase'`?
///
/// Mirrors Vim's `pat_has_uppercase()`: a backslash escape and the character it
/// escapes are skipped, so `/\Sfoo` is *not* "has uppercase".
pub fn pat_has_uppercase(pat: &str) -> bool {
    let chars: Vec<char> = pat.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' {
            match chars.get(i + 1) {
                Some('_') | Some('%') if i + 2 < chars.len() => i += 3,
                Some(_) => i += 2,
                None => i += 1,
            }
        } else if chars[i].is_uppercase() {
            return true;
        } else {
            i += 1;
        }
    }
    false
}

/// Escape `s` so it matches literally inside a Rust regex.
fn push_literal(out: &mut String, c: char) {
    if "\\.+*?()|[]{}^$#&~-".contains(c) {
        out.push('\\');
    }
    out.push(c);
}

/// Escape a whole string as a literal Rust-regex fragment.
pub fn escape_literal(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        push_literal(&mut out, c);
    }
    out
}

/// Escape a string so it matches literally when re-parsed as a **Vim**
/// pattern under the current `'magic'` setting. Used by `*` / `#`,
/// which wrap the word under the cursor in `\<` … `\>` and then run it back
/// through [`compile_with_keyword_class`] at that same `magic` level.
///
/// Which characters need a backslash to stay literal depends on `magic`,
/// mirroring real Vim (`vim_strsave_escaped(ptr, magic_isset() ? "/.*$^~["
/// : "/^$")`): under `magic`, `.`, `*`, `~` and `[` are special unless
/// escaped, so all of them (plus the anchors and the `/` delimiter) need
/// escaping; under `nomagic`, those four are already literal — only the
/// anchors `^`/`$` and the `/` delimiter need it. Escaping a char that is
/// *not* special in the current mode would be wrong in the other direction:
/// a bare backslash in `nomagic` mode makes the next character special, so
/// escaping e.g. `.` there would turn a literal dot into "match any char".
pub fn escape_vim_literal(s: &str, magic: bool) -> String {
    let needs_escape = if magic { "\\/.*$^~[]" } else { "\\/^$" };
    let mut out = String::new();
    for c in s.chars() {
        if needs_escape.contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Character-class expansions for Vim's single-letter classes.
///
/// Every *negated* class (`[^...]`) excludes `\n` from the table itself —
/// in real Vim, only a `\_`-prefixed atom ever crosses a line boundary, so
/// bare `\D`/`\S`/`\W`/etc. must not match the embedded `\n` that joins
/// lines together once a multi-line pool is searched as one string (`:h
/// /\S` and friends never mention `<NL>`; only `:h /\_` does). The
/// `\_`-prefixed path (`Translator::run`'s `'_'` arm) wraps whatever this
/// returns in `(?:…|\n)`, which adds `\n` back explicitly — so excluding it
/// here doesn't change `\_`-prefixed behaviour at all, only the bare one.
fn class_for(c: char) -> Option<&'static str> {
    Some(match c {
        's' => "[ \\t]",
        'S' => "[^ \\t\\n]",
        'd' => "[0-9]",
        'D' => "[^0-9\\n]",
        'w' => "[0-9A-Za-z_]",
        'W' => "[^0-9A-Za-z_\\n]",
        'a' => "[A-Za-z]",
        'A' => "[^A-Za-z\\n]",
        'l' => "[a-z]",
        'L' => "[^a-z\\n]",
        'u' => "[A-Z]",
        'U' => "[^A-Z\\n]",
        'x' => "[0-9A-Fa-f]",
        'X' => "[^0-9A-Fa-f\\n]",
        'o' => "[0-7]",
        'O' => "[^0-7\\n]",
        'h' => "[A-Za-z_]",
        'H' => "[^A-Za-z_\\n]",
        'i' => "[0-9A-Za-z_]",
        'I' => "[A-Za-z_]",
        // `k`/`K` are handled dynamically by `Translator::class_for_dynamic`
        // (`'iskeyword'`-driven) — not reachable via this table, kept
        // here only as the defensive fallback `keyword_class_fallback` uses
        'k' => "[0-9A-Za-z_]",
        'K' => "[A-Za-z_]",
        'f' => "[^ \\t\\n]",
        'F' => "[^ \\t0-9\\n]",
        'p' => "[ -~]",
        'P' => "[ -~&&[^0-9]]",
        _ => return None,
    })
}

struct Translator<'a> {
    chars: Vec<char>,
    i: usize,
    magic: Magic,
    out: String,
    /// Output byte offset at which each Vim capture group opened.
    group_offsets: Vec<usize>,
    zs: Option<usize>,
    ze: Option<usize>,
    case_override: Option<CaseOverride>,
    /// `~` expands to this (already Vim-escaped) previous substitute string.
    last_sub: &'a str,
    /// True right after `\(`, `\|`, or at pattern start — where `^` is an anchor.
    at_start: bool,
    /// `true` once a `\1`..`\9` backreference atom has been emitted.
    has_backref: bool,
    /// `true` once a `\@=`/`\@!`/`\@<=`/`\@<!` look-around has been emitted.
    has_lookaround: bool,
    /// Output byte offset at which each currently-open bracketed group
    /// (capturing `\(` or non-capturing `\%(`) began — used by `\@=` and
    /// friends to find the atom they apply to when it closes.
    bracket_stack: Vec<usize>,
    /// Output byte offset at which the most recently completed atom began,
    /// so `\@=` / `\@!` / `\@<=` / `\@<!` know what to wrap. `None` right
    /// after something that isn't a repeatable/lookaround-able atom (pattern
    /// start, `\|`, an unclosed group).
    last_atom_start: Option<usize>,
    /// Position assertions collected from `\%23l` / `\%23c` / `\%V`.
    pos_constraints: Vec<PosConstraint>,
    /// `true` once an atom has been emitted that can actually consume an
    /// embedded `\n` — set exactly at the emission points that do so (a
    /// literal `\n` atom or in-collection `\n` escape, a `\_`-prefixed
    /// atom/class/collection, or a `\%d10`/`\%x0a` character-code literal
    /// equal to `\n`), never inferred from the translated text afterwards.
    /// A substring check on the output (`out.contains("\\n")`) would be
    /// exact only as long as nothing else ever wrote that two-character
    /// sequence — the negated-class fix above now writes `\n` into every
    /// bare negated class/collection precisely so it *doesn't* cross lines,
    /// which would make that substring check misfire for every one of them.
    spans_lines: bool,
    /// `[...]`-body fragments for `\k` / `\K` (`:h /\k`), derived from the
    /// host's current `'iskeyword'` option and supplied by the caller —
    /// see [`translate_with_keyword_class`].
    keyword_class: (String, String),
}

impl<'a> Translator<'a> {
    /// Like [`class_for`], but resolves `\k`/`\K` dynamically against
    /// `'iskeyword'` instead of the fixed ASCII fallback — every
    /// other letter is unaffected.
    fn class_for_dynamic(&self, c: char) -> Option<String> {
        match c {
            'k' => Some(format!("[{}]", self.keyword_class.0)),
            'K' => Some(format!("[{}]", self.keyword_class.1)),
            _ => class_for(c).map(str::to_string),
        }
    }
}

/// Placeholder marker for a not-yet-resolved backreference: NUL followed by
/// the referenced Vim group's ASCII digit. `\zs`/`\ze` insert `(`/`)` into
/// `out` *after* the whole pattern has been scanned, which can renumber
/// groups that opened after the injection point — so a backreference can't
/// be resolved to its final Rust group number until that renumbering is
/// done. NUL never otherwise appears in translated output (no atom emits
/// it), so it is safe to use as a private marker byte here.
const BACKREF_MARK: char = '\u{0}';

impl<'a> Translator<'a> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.i).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek();
        if c.is_some() {
            self.i += 1;
        }
        c
    }

    /// Is `c` special *without* a backslash at the current magic level?
    fn bare_special(&self, c: char) -> bool {
        match self.magic {
            Magic::VeryMagic => !(c.is_alphanumeric() || c == '_'),
            Magic::Magic => matches!(c, '.' | '*' | '[' | ']' | '^' | '$' | '~' | '\\'),
            Magic::NoMagic => matches!(c, '^' | '$' | '\\'),
            Magic::VeryNoMagic => c == '\\',
        }
    }

    /// Consume a `{...}` / `\{...}` multi and emit the Rust equivalent.
    ///
    /// Vim accepts `\{n,m}`, `\{n,m\}`, `\{-}` (non-greedy `*`), `\{-n,m}` and
    /// the degenerate `\{}` (= `*`).
    fn multi(&mut self) -> Result<(), String> {
        let mut body = String::new();
        loop {
            match self.bump() {
                Some('}') => break,
                Some('\\') => match self.bump() {
                    Some('}') => break,
                    Some(c) => body.push(c),
                    None => return Err("E554: Syntax error in \\{...}".to_string()),
                },
                Some(c) => body.push(c),
                None => return Err("E554: Syntax error in \\{...}".to_string()),
            }
        }
        let (lazy, body) = match body.strip_prefix('-') {
            Some(rest) => (true, rest.to_string()),
            None => (false, body),
        };
        if body.is_empty() {
            self.out.push('*');
        } else {
            if !body.chars().all(|c| c.is_ascii_digit() || c == ',') {
                return Err("E554: Syntax error in \\{...}".to_string());
            }
            self.out.push('{');
            self.out.push_str(&body);
            self.out.push('}');
        }
        if lazy {
            self.out.push('?');
        }
        Ok(())
    }

    /// Copy a `[...]` collection through, translating Vim quirks.
    fn collection(&mut self) -> Result<(), String> {
        // `[` with no closing `]` is a literal `[` in Vim.
        let close = {
            let mut j = self.i;
            if self.chars.get(j) == Some(&'^') {
                j += 1;
            }
            if self.chars.get(j) == Some(&']') {
                j += 1;
            }
            let mut found = None;
            while j < self.chars.len() {
                if self.chars[j] == '\\' {
                    j += 2;
                    continue;
                }
                if self.chars[j] == '[' && self.chars.get(j + 1) == Some(&':') {
                    // POSIX class — skip to `:]`
                    j += 2;
                    while j < self.chars.len() && self.chars[j] != ':' {
                        j += 1;
                    }
                    j += 2;
                    continue;
                }
                if self.chars[j] == ']' {
                    found = Some(j);
                    break;
                }
                j += 1;
            }
            found
        };
        let Some(close) = close else {
            self.out.push_str("\\[");
            return Ok(());
        };

        self.out.push('[');
        if self.peek() == Some('^') {
            self.out.push('^');
            // Vim's `[^...]` never crosses a line boundary bare — only a
            // `\_[^...]` does, and that wrapper (`Translator::run`'s `'_'`
            // arm) re-adds `\n` explicitly via `(?:…|\n)`, so excluding it
            // here too is a no-op for that path and the needed fix for the
            // bare one.
            self.out.push_str("\\n");
            self.i += 1;
        }
        if self.peek() == Some(']') {
            // Vim's `[]abc]` — a leading `]` is literal.
            self.out.push_str("\\]");
            self.i += 1;
        }
        while self.i < close {
            let c = self.chars[self.i];
            self.i += 1;
            match c {
                '\\' => {
                    let n = self.bump().unwrap_or('\\');
                    match n {
                        'n' => {
                            self.spans_lines = true;
                            self.out.push_str("\\n");
                        }
                        't' => self.out.push_str("\\t"),
                        'r' => self.out.push_str("\\r"),
                        'e' => self.out.push_str("\\x1b"),
                        '\\' => self.out.push_str("\\\\"),
                        ']' => self.out.push_str("\\]"),
                        '^' => self.out.push_str("\\^"),
                        '-' => self.out.push_str("\\-"),
                        other => {
                            if "[](){}.*+?|$&~#".contains(other) {
                                self.out.push('\\');
                            }
                            self.out.push(other);
                        }
                    }
                }
                '[' if self.chars.get(self.i) == Some(&':') => {
                    // POSIX class: copy verbatim, Rust understands these.
                    self.out.push_str("[:");
                    self.i += 1;
                    while self.i < self.chars.len() && self.chars[self.i] != ':' {
                        self.out.push(self.chars[self.i]);
                        self.i += 1;
                    }
                    self.out.push_str(":]");
                    self.i += 2;
                }
                '[' => self.out.push_str("\\["),
                '&' => self.out.push_str("\\&"),
                '~' => self.out.push_str("\\~"),
                '#' => self.out.push_str("\\#"),
                other => self.out.push(other),
            }
        }
        self.out.push(']');
        self.i = close + 1;
        Ok(())
    }

    fn open_group(&mut self) {
        let offset = self.out.len();
        self.group_offsets.push(offset);
        self.bracket_stack.push(offset);
        self.out.push('(');
    }

    /// Shift every recorded offset `>= start` by `delta` bytes — called after
    /// `\@=`/`\@!`/`\@<=`/`\@<!` inserts a prefix ahead of an already-emitted
    /// atom, which pushes everything from `start` onward forward in `out`.
    /// Without this, `\zs`/`\ze`/group-numbering offsets recorded *inside*
    /// the wrapped atom (e.g. `\(foo\zsbar\)\@=`) would point at the wrong
    /// byte once the lookaround prefix is spliced in ahead of them.
    fn shift_offsets_from(&mut self, start: usize, delta: usize) {
        if let Some(z) = self.zs {
            if z >= start {
                self.zs = Some(z + delta);
            }
        }
        if let Some(z) = self.ze {
            if z >= start {
                self.ze = Some(z + delta);
            }
        }
        for o in self.group_offsets.iter_mut() {
            if *o >= start {
                *o += delta;
            }
        }
        for o in self.bracket_stack.iter_mut() {
            if *o >= start {
                *o += delta;
            }
        }
    }

    /// `\%d123` / `\%x2a` — a decimal or hex character code, emitted as the
    /// literal character it names.
    fn push_char_code(&mut self, radix: u32, max_digits: usize) -> Result<(), String> {
        let mut digits = String::new();
        while digits.len() < max_digits {
            match self.peek() {
                Some(c) if c.is_digit(radix) => {
                    digits.push(c);
                    self.i += 1;
                }
                _ => break,
            }
        }
        if digits.is_empty() {
            return Err("E-vimcode: \\%d / \\%x require at least one digit".to_string());
        }
        let code = u32::from_str_radix(&digits, radix)
            .map_err(|_| "E-vimcode: invalid character code".to_string())?;
        let ch =
            char::from_u32(code).ok_or_else(|| "E-vimcode: invalid character code".to_string())?;
        if ch == '\n' {
            self.spans_lines = true;
        }
        push_literal(&mut self.out, ch);
        Ok(())
    }

    /// `\%23l` / `\%<23l` / `\%>23l` (or `c` for column) — parse the number
    /// and comparator and record a [`PosConstraint`]. `first` is the char
    /// already consumed after `\%` — either the first digit, or `<`/`>`.
    fn pos_constraint(&mut self, first: char) -> Result<(), String> {
        let cmp = match first {
            '<' => Cmp::Lt,
            '>' => Cmp::Gt,
            _ => Cmp::Eq,
        };
        let mut digits = String::new();
        if cmp == Cmp::Eq {
            digits.push(first);
        }
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() {
                digits.push(c);
                self.i += 1;
            } else {
                break;
            }
        }
        if digits.is_empty() {
            return Err("E-vimcode: \\%< / \\%> require a number".to_string());
        }
        let n: usize = digits
            .parse()
            .map_err(|_| "E-vimcode: number too large".to_string())?;
        match self.bump() {
            Some('l') => self.pos_constraints.push(PosConstraint::Line(cmp, n)),
            Some('c') => self.pos_constraints.push(PosConstraint::Col(cmp, n)),
            Some('v') => {
                return Err(
                    "E-vimcode: \\%v (virtual column) is not supported by this regex engine"
                        .to_string(),
                )
            }
            _ => {
                return Err("E-vimcode: expected 'l' or 'c' after \\%<n / \\%>n / \\%n".to_string())
            }
        }
        Ok(())
    }

    /// Handle an atom whose Vim meaning is "special", regardless of whether it
    /// arrived bare (very-magic) or backslashed (magic).
    fn special(&mut self, c: char) -> Result<bool, String> {
        match c {
            '(' => {
                self.open_group();
                self.at_start = true;
                return Ok(true);
            }
            ')' => {
                self.out.push(')');
                if let Some(offset) = self.bracket_stack.pop() {
                    self.last_atom_start = Some(offset);
                }
            }
            '|' => {
                self.out.push('|');
                self.at_start = true;
                return Ok(true);
            }
            '+' => self.out.push('+'),
            '?' | '=' => self.out.push('?'),
            '{' => self.multi()?,
            '@' => {
                // `\@=` / `\@!` / `\@<=` / `\@<!` — look-around, applied to
                // the atom that was just emitted (almost always a `\(...\)`
                // or `\%(...\)` group, but any single atom qualifies).
                // `fancy_regex` supports this natively, so this is a pure
                // syntax rewrite of the atom already sitting in `self.out`.
                let Some(start) = self.last_atom_start.take() else {
                    return Err("E-vimcode: \\@=/\\@!/\\@<=/\\@<! must follow an atom".to_string());
                };
                let prefix =
                    match self.bump() {
                        Some('=') => "(?=",
                        Some('!') => "(?!",
                        Some('<') => match self.bump() {
                            Some('=') => "(?<=",
                            Some('!') => "(?<!",
                            _ => return Err("E59: Invalid character after \\@<".to_string()),
                        },
                        Some('>') => return Err(
                            "E-vimcode: \\@> (atomic group) is not supported by this regex engine"
                                .to_string(),
                        ),
                        _ => return Err("E59: Invalid character after \\@".to_string()),
                    };
                let body = self.out.split_off(start);
                self.out.push_str(prefix);
                self.shift_offsets_from(start, prefix.len());
                self.out.push_str(&body);
                self.out.push(')');
                self.has_lookaround = true;
            }
            '<' => self.out.push_str("\\b"),
            '>' => self.out.push_str("\\b"),
            '%' => {
                match self.bump() {
                    Some('(') => {
                        let offset = self.out.len();
                        self.bracket_stack.push(offset);
                        self.out.push_str("(?:");
                        self.at_start = true;
                    }
                    Some('^') => {
                        self.out.push_str("\\A");
                        self.at_start = true;
                    }
                    Some('$') => {
                        self.out.push_str("\\z");
                        self.at_start = true;
                    }
                    Some('V') => {
                        self.pos_constraints.push(PosConstraint::Visual);
                        self.at_start = true;
                    }
                    Some('[') => {
                        return Err(
                            "E-vimcode: \\%[...] (optional sequence) is not supported by this \
                             regex engine — no backtracking-optional-sequence primitive exists \
                             in `regex`/`fancy_regex`"
                                .to_string(),
                        )
                    }
                    Some('d') => self.push_char_code(10, usize::MAX)?,
                    Some('x') => self.push_char_code(16, 2)?,
                    Some(c @ ('<' | '>' | '0'..='9')) => {
                        self.pos_constraint(c)?;
                        self.at_start = true;
                    }
                    Some(other) => {
                        return Err(format!(
                            "E-vimcode: \\%{other} is not supported by this regex engine"
                        ))
                    }
                    None => return Err("E682: Invalid search pattern".to_string()),
                }
                return Ok(true);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn run(&mut self) -> Result<(), String> {
        while let Some(c) = self.bump() {
            let was_start = self.at_start;
            self.at_start = false;
            // Byte offset in `out` before this iteration emits anything —
            // whatever gets appended between here and the end of the loop
            // body is this iteration's atom, the target `\@=`/`\@!` (etc.)
            // would wrap if it appears right after. `special()` manages
            // `last_atom_start` itself for `(` / `)` / `\@=` (a bracket can
            // span many iterations, and `\@=` consumes the marker outright);
            // `last_atom_before` lets the generic tracking below detect that
            // and skip clobbering it.
            let atom_start = self.out.len();
            let last_atom_before = self.last_atom_start;
            if c == '\\' {
                let Some(n) = self.bump() else {
                    return Err("E682: Invalid search pattern".to_string());
                };
                match n {
                    'v' => {
                        self.magic = Magic::VeryMagic;
                        self.at_start = was_start;
                    }
                    'V' => {
                        self.magic = Magic::VeryNoMagic;
                        self.at_start = was_start;
                    }
                    'm' => {
                        self.magic = Magic::Magic;
                        self.at_start = was_start;
                    }
                    'M' => {
                        self.magic = Magic::NoMagic;
                        self.at_start = was_start;
                    }
                    'c' => {
                        self.case_override = Some(CaseOverride::Ignore);
                        self.at_start = was_start;
                    }
                    'C' => {
                        self.case_override = Some(CaseOverride::Match);
                        self.at_start = was_start;
                    }
                    'z' => match self.bump() {
                        Some('s') => {
                            self.zs = Some(self.out.len());
                            self.at_start = was_start;
                        }
                        Some('e') => {
                            self.ze = Some(self.out.len());
                            self.at_start = was_start;
                        }
                        _ => return Err("E68: Invalid character after \\z".to_string()),
                    },
                    'n' => {
                        self.spans_lines = true;
                        self.out.push_str("\\n");
                    }
                    't' => self.out.push_str("\\t"),
                    'r' => self.out.push_str("\\r"),
                    'e' => self.out.push_str("\\x1b"),
                    '1'..='9' => {
                        // The final Rust group number isn't known until the
                        // whole pattern has been scanned (`\zs`/`\ze` can
                        // still renumber groups that open later) — emit a
                        // placeholder and resolve it in `translate()`.
                        self.has_backref = true;
                        self.out.push(BACKREF_MARK);
                        self.out.push(n);
                    }
                    '&' => {
                        return Err(
                            "E-vimcode: \\& (branch concat) is not supported by this regex \
                             engine — no bounded-backtracking primitive for \"match this \
                             branch, but report the last one\" exists in `regex`/`fancy_regex`"
                                .to_string(),
                        )
                    }
                    '_' => match self.bump() {
                        // `\_x` — like the plain atom `x`, but end-of-line
                        // (the `\n` embedded in the whole-buffer match text)
                        // is also accepted, so the atom can span lines.
                        Some('.') => {
                            self.spans_lines = true;
                            self.out.push_str("(?:.|\\n)");
                        }
                        Some('^') => self.out.push('^'),
                        Some('$') => self.out.push('$'),
                        Some('[') => {
                            let mark = self.out.len();
                            self.collection()?;
                            let cls = self.out.split_off(mark);
                            self.spans_lines = true;
                            self.out.push_str("(?:");
                            self.out.push_str(&cls);
                            self.out.push_str("|\\n)");
                        }
                        Some(x) if self.class_for_dynamic(x).is_some() => {
                            let cls = self.class_for_dynamic(x).expect("checked Some above");
                            self.spans_lines = true;
                            self.out.push_str("(?:");
                            self.out.push_str(&cls);
                            self.out.push_str("|\\n)");
                        }
                        Some(other) => {
                            return Err(format!(
                                "E-vimcode: \\_{other} is not supported by this regex engine"
                            ))
                        }
                        None => return Err("E682: Invalid search pattern".to_string()),
                    },
                    // `. * ^ $ ~ [ ]`: whether *bare* is special
                    // depends on the magic level (`bare_special`), but a
                    // backslash always **toggles** it — under `magic` that
                    // means "make literal" (the common case, already the
                    // `push_literal` fallback below), but under `nomagic`/
                    // `\V`, where these are literal bare, the escaped form
                    // must toggle back *to* special (`:h magic`'s "\."/"\*"
                    // rows under those columns) — e.g. `\.` under `nomagic`
                    // must still mean "matches any character", not a
                    // literal dot.
                    c @ ('.' | '*' | '^' | '$' | '~' | '[' | ']')
                        if self.magic != Magic::VeryMagic =>
                    {
                        if self.bare_special(c) {
                            push_literal(&mut self.out, c);
                        } else {
                            self.push_toggled_special(c, was_start)?;
                        }
                    }
                    _ => {
                        if let Some(cls) = self.class_for_dynamic(n) {
                            self.out.push_str(&cls);
                        } else if self.magic == Magic::VeryMagic {
                            // In very-magic a backslash always makes the next
                            // character literal.
                            push_literal(&mut self.out, n);
                        } else if self.special(n)? {
                            // handled
                        } else {
                            push_literal(&mut self.out, n);
                        }
                    }
                }
                if self.last_atom_start == last_atom_before && self.out.len() > atom_start {
                    self.last_atom_start = Some(atom_start);
                }
                continue;
            }

            if !self.bare_special(c) {
                if self.magic == Magic::VeryMagic && (c.is_alphanumeric() || c == '_') {
                    self.out.push(c);
                } else {
                    push_literal(&mut self.out, c);
                }
                self.last_atom_start = Some(atom_start);
                continue;
            }

            match c {
                '^' => {
                    if was_start {
                        self.out.push('^');
                    } else {
                        self.out.push_str("\\^");
                    }
                }
                '$' => {
                    if self.at_dollar_end() {
                        self.out.push('$');
                    } else {
                        self.out.push_str("\\$");
                    }
                }
                '.' => self.out.push('.'),
                '*' => {
                    if self.out.is_empty() || was_start {
                        self.out.push_str("\\*");
                    } else {
                        self.out.push('*');
                    }
                }
                '[' => self.collection()?,
                ']' => self.out.push_str("\\]"),
                '~' => {
                    let sub = self.last_sub.to_string();
                    self.out.push_str(&escape_literal(&sub));
                }
                _ => {
                    if self.magic == Magic::VeryMagic {
                        if !self.special(c)? {
                            push_literal(&mut self.out, c);
                        }
                    } else {
                        push_literal(&mut self.out, c);
                    }
                }
            }
            if self.last_atom_start == last_atom_before && self.out.len() > atom_start {
                self.last_atom_start = Some(atom_start);
            }
        }
        Ok(())
    }

    /// `$` is an anchor only at the very end of the pattern or immediately
    /// before `\|` / `\)` (or their very-magic bare forms).
    fn at_dollar_end(&self) -> bool {
        match self.chars.get(self.i) {
            None => true,
            Some('\\') => matches!(self.chars.get(self.i + 1), Some('|') | Some(')')),
            Some('|') | Some(')') => self.magic == Magic::VeryMagic,
            _ => false,
        }
    }

    /// Emit the special (as opposed to literal) form of `c`, one of
    /// `. * ^ $ ~ [ ]` — i.e. exactly what `run()`'s own bare-character
    /// match would emit for `c` if it appeared unescaped. Used from the
    /// escaped-atom branch when the current magic level makes `c`
    /// literal bare (`nomagic`/`\V`), so a backslash in front of it must
    /// toggle it *to* special rather than *away from* it. `was_start` is
    /// the caller's `self.at_start` snapshot from before the backslash was
    /// consumed — `^` and `*` need it exactly the way the bare-char match
    /// does, for the same reason.
    fn push_toggled_special(&mut self, c: char, was_start: bool) -> Result<(), String> {
        match c {
            '^' => {
                if was_start {
                    self.out.push('^');
                } else {
                    self.out.push_str("\\^");
                }
            }
            '$' => {
                if self.at_dollar_end() {
                    self.out.push('$');
                } else {
                    self.out.push_str("\\$");
                }
            }
            '.' => self.out.push('.'),
            '*' => {
                if self.out.is_empty() || was_start {
                    self.out.push_str("\\*");
                } else {
                    self.out.push('*');
                }
            }
            '[' => self.collection()?,
            ']' => self.out.push_str("\\]"),
            '~' => {
                let sub = self.last_sub.to_string();
                self.out.push_str(&escape_literal(&sub));
            }
            _ => unreachable!("push_toggled_special is only called for . * ^ $ ~ [ ]"),
        }
        Ok(())
    }
}

/// Translate a Vim pattern into Rust `regex` source, using the historical
/// ASCII-only `\k`/`\K` classes (`:h /\k`) — this module's own unit tests
/// use this and don't exercise `'iskeyword'`. The real, `'iskeyword'`-aware
/// caller path is [`compile_with_keyword_class`] (via
/// [`translate_with_keyword_class`]); [`compile`] is the same ASCII
/// default as this fn, for callers that don't have a `Settings` to hand.
///
/// `last_sub` is the previous `:s` replacement text, which `~` expands to.
#[cfg(test)]
fn translate(pattern: &str, magic: Magic, last_sub: &str) -> Result<Translation, String> {
    translate_with_keyword_class(pattern, magic, last_sub, "0-9A-Za-z_", "A-Za-z_")
}

/// Translate a Vim pattern into Rust `regex` source.
///
/// `last_sub` is the previous `:s` replacement text, which `~` expands to.
/// `keyword_class`/`keyword_class_no_digits` are the `[...]`-body fragments
/// `\k`/`\K` expand to, derived from the host's `'iskeyword'` option — the
/// caller (e.g. [`crate::HostContext`]) is the intended source for these
/// two, not this module.
pub fn translate_with_keyword_class(
    pattern: &str,
    magic: Magic,
    last_sub: &str,
    keyword_class: &str,
    keyword_class_no_digits: &str,
) -> Result<Translation, String> {
    let mut t = Translator {
        chars: pattern.chars().collect(),
        i: 0,
        magic,
        out: String::new(),
        group_offsets: Vec::new(),
        zs: None,
        ze: None,
        case_override: None,
        last_sub,
        at_start: true,
        has_backref: false,
        has_lookaround: false,
        bracket_stack: Vec::new(),
        last_atom_start: None,
        pos_constraints: Vec::new(),
        spans_lines: false,
        keyword_class: (
            keyword_class.to_string(),
            keyword_class_no_digits.to_string(),
        ),
    };
    t.run()?;

    let Translator {
        mut out,
        group_offsets,
        zs,
        ze,
        case_override,
        has_backref,
        has_lookaround,
        pos_constraints,
        spans_lines,
        ..
    } = t;

    let mut span_group = None;
    let mut group_map: Vec<usize> = (0..=group_offsets.len()).collect();

    if zs.is_some() || ze.is_some() {
        let open_at = zs.unwrap_or(0);
        let close_at = ze.unwrap_or(out.len());
        if close_at < open_at {
            return Err("E-vimcode: \\ze appears before \\zs".to_string());
        }
        // Insert the closing paren first so the opening insert offset stays valid.
        out.insert(close_at, ')');
        out.insert(open_at, '(');
        // The injected group's number is one more than the count of user groups
        // that open before it.
        let before = group_offsets.iter().filter(|&&o| o < open_at).count();
        span_group = Some(before + 1);
        group_map = (0..=group_offsets.len())
            .map(|n| if n > before { n + 1 } else { n })
            .collect();
    }

    if has_backref {
        out = resolve_backref_marks(&out, &group_map);
    }

    Ok(Translation {
        regex: out,
        case_override,
        span_group,
        group_map,
        has_backref,
        has_lookaround,
        pos_constraints,
        spans_lines,
    })
}

/// Replace each deferred `BACKREF_MARK<digit>` placeholder with the Rust
/// backreference syntax `\N`, where `N` is the Vim group's final Rust group
/// number — resolved only now that `\zs`/`\ze` renumbering (if any) is known.
///
/// A digit outside `group_map`'s range (referencing a group the pattern
/// never defines) is passed through unmapped; `fancy_regex::Regex::new`
/// rejects that as `Err(InvalidBackref)` rather than panicking, which is the
/// desired "fail, don't crash" behaviour for `\0` and undefined groups
fn resolve_backref_marks(src: &str, group_map: &[usize]) -> String {
    let mut out = String::with_capacity(src.len());
    let mut chars = src.chars();
    while let Some(c) = chars.next() {
        if c == BACKREF_MARK {
            let Some(d) = chars.next() else {
                break;
            };
            let vim_n = d.to_digit(10).expect("marker always followed by a digit") as usize;
            let rust_n = group_map.get(vim_n).copied().unwrap_or(vim_n);
            out.push('\\');
            out.push_str(&rust_n.to_string());
        } else {
            out.push(c);
        }
    }
    out
}

/// A single match, uniform across [`CompiledRegex::Fast`]'s `regex::Match`
/// and [`CompiledRegex::Backref`]'s `fancy_regex::Match` — same shape, two
/// crates.
#[derive(Clone, Copy)]
pub struct CapMatch<'t> {
    start: usize,
    end: usize,
    text: &'t str,
}

impl<'t> CapMatch<'t> {
    pub fn start(&self) -> usize {
        self.start
    }
    pub fn end(&self) -> usize {
        self.end
    }
    pub fn as_str(&self) -> &'t str {
        self.text
    }
}

/// One match's capture groups, uniform across the fast/backref engines.
pub enum Captures<'t> {
    Fast(regex::Captures<'t>),
    Backref(fancy_regex::Captures<'t>),
}

impl<'t> Captures<'t> {
    pub fn get(&self, i: usize) -> Option<CapMatch<'t>> {
        match self {
            Captures::Fast(c) => c.get(i).map(|m| CapMatch {
                start: m.start(),
                end: m.end(),
                text: m.as_str(),
            }),
            Captures::Backref(c) => c.get(i).map(|m| CapMatch {
                start: m.start(),
                end: m.end(),
                text: m.as_str(),
            }),
        }
    }
}

/// The compiled regex backing a [`Compiled`] pattern.
///
/// `regex`'s automaton is provably linear-time, which is a permanent design
/// constraint that rules out backreferences entirely — not a missing
/// feature to work around. `fancy_regex` layers a backtracking VM on top of
/// `regex` and is used *only* when the pattern actually contains `\1`..`\9`,
/// so the common (and hot) case keeps `regex`'s speed and guarantees.
#[derive(Debug)]
pub enum CompiledRegex {
    Fast(regex::Regex),
    Backref(fancy_regex::Regex),
}

/// Does `actual` satisfy `cmp` against `want`?
fn cmp_ok(cmp: Cmp, actual: usize, want: usize) -> bool {
    match cmp {
        Cmp::Eq => actual == want,
        Cmp::Lt => actual < want,
        Cmp::Gt => actual > want,
    }
}

/// 1-indexed (line, byte-column) of `byte_pos` within `text`, counting `\n`
/// bytes seen so far — `text` is always the whole-buffer string `vim_regex`
/// matches against (see module docs), so this needs no `Rope`/engine
/// coupling, just a linear scan.
fn line_col_at(text: &str, byte_pos: usize) -> (usize, usize) {
    let mut line = 1usize;
    let mut last_nl = None;
    for (i, b) in text.as_bytes()[..byte_pos.min(text.len())]
        .iter()
        .enumerate()
    {
        if *b == b'\n' {
            line += 1;
            last_nl = Some(i);
        }
    }
    let col = match last_nl {
        Some(nl) => byte_pos - nl,
        None => byte_pos + 1,
    };
    (line, col)
}

/// Translate and compile in one step, applying `'ignorecase'` / `'smartcase'`.
///
/// * `ignorecase` / `smartcase` are the option values;
/// * `smartcase_applies` is false for `*`, `#` and `gd`, which per
///   `:h 'smartcase'` never consult the option;
/// * a `\c` / `\C` in the pattern overrides both;
/// * `visual_range` is the last Visual selection's byte range within the
///   text this will be matched against, used only if the pattern contains
///   `\%V`.
#[derive(Debug)]
pub struct Compiled {
    pub regex: CompiledRegex,
    pub span_group: Option<usize>,
    pub group_map: Vec<usize>,
    pos_constraints: Vec<PosConstraint>,
    visual_range: Option<(usize, usize)>,
    /// `true` when a match of this pattern can consume an embedded `\n` —
    /// a literal `\n` atom, a `\_`-prefixed atom/class, or a `\n` inside a
    /// `[...]` collection. A caller that otherwise matches one document
    /// line at a time (`:s`'s own per-line walk) needs this to know when
    /// it must widen its match window to a multi-line join instead, since
    /// a pattern like `foo\_sbar` can never match a single line's text on
    /// its own — it needs the `\n` that joins it to the next one, present
    /// only once lines are matched as a joined whole-buffer string.
    pub spans_lines: bool,
}

impl Compiled {
    /// Byte span the match *reports*, honouring `\zs` / `\ze`.
    pub fn span(&self, caps: &Captures) -> (usize, usize) {
        match self.span_group.and_then(|g| caps.get(g)) {
            Some(m) => (m.start(), m.end()),
            None => {
                let m = caps.get(0).expect("group 0 always matches");
                (m.start(), m.end())
            }
        }
    }

    /// Does the match starting at byte `start` satisfy every `\%23l` /
    /// `\%23c` / `\%V` constraint the pattern carries?
    fn pos_ok(&self, text: &str, start: usize) -> bool {
        if self.pos_constraints.is_empty() {
            return true;
        }
        let mut line_col: Option<(usize, usize)> = None;
        for constraint in &self.pos_constraints {
            match constraint {
                PosConstraint::Line(cmp, n) => {
                    let (line, _) = *line_col.get_or_insert_with(|| line_col_at(text, start));
                    if !cmp_ok(*cmp, line, *n) {
                        return false;
                    }
                }
                PosConstraint::Col(cmp, n) => {
                    let (_, col) = *line_col.get_or_insert_with(|| line_col_at(text, start));
                    if !cmp_ok(*cmp, col, *n) {
                        return false;
                    }
                }
                PosConstraint::Visual => match self.visual_range {
                    Some((lo, hi)) if start >= lo && start < hi => {}
                    _ => return false,
                },
            }
        }
        true
    }

    /// First raw engine match at-or-after byte offset `at`, with no
    /// constraint filtering.
    fn raw_captures_at<'t>(&self, text: &'t str, at: usize) -> Option<Captures<'t>> {
        match &self.regex {
            CompiledRegex::Fast(re) => re.captures_at(text, at).map(Captures::Fast),
            CompiledRegex::Backref(re) => re
                .captures_from_pos(text, at)
                .ok()
                .flatten()
                .map(Captures::Backref),
        }
    }

    pub fn is_match(&self, text: &str) -> bool {
        if self.pos_constraints.is_empty() {
            return match &self.regex {
                CompiledRegex::Fast(re) => re.is_match(text),
                // A catastrophic-backtrack pattern hits fancy_regex's backtrack
                // limit and returns `Err`; treat that as "no match" rather than
                // propagating a panic.
                CompiledRegex::Backref(re) => re.is_match(text).unwrap_or(false),
            };
        }
        self.captures_at(text, 0).is_some()
    }

    pub fn captures<'t>(&self, text: &'t str) -> Option<Captures<'t>> {
        if self.pos_constraints.is_empty() {
            return match &self.regex {
                CompiledRegex::Fast(re) => re.captures(text).map(Captures::Fast),
                CompiledRegex::Backref(re) => {
                    re.captures(text).ok().flatten().map(Captures::Backref)
                }
            };
        }
        self.captures_at(text, 0)
    }

    /// Captures for the first match starting at-or-after byte offset `at`
    /// that also satisfies every `\%23l`/`\%23c`/`\%V` constraint — retries
    /// at the next candidate start when a raw engine match fails one.
    pub fn captures_at<'t>(&self, text: &'t str, at: usize) -> Option<Captures<'t>> {
        if self.pos_constraints.is_empty() {
            return self.raw_captures_at(text, at);
        }
        let mut pos = at;
        loop {
            if pos > text.len() {
                return None;
            }
            let caps = self.raw_captures_at(text, pos)?;
            let m = caps.get(0).expect("group 0 always matches");
            let (mstart, mend) = (m.start(), m.end());
            if self.pos_ok(text, mstart) {
                return Some(caps);
            }
            // Constraint failed at this position — advance past the whole
            // raw match (or by one char for an empty match) and retry, same
            // non-overlap rule `match_spans` uses below.
            let next = if mend > pos { mend } else { pos + 1 };
            pos = next;
            while pos < text.len() && !text.is_char_boundary(pos) {
                pos += 1;
            }
        }
    }

    /// Every non-overlapping match's *reported* span (honouring `\zs`/`\ze`).
    ///
    /// Vim enumerates matches **non-overlapping**: `searchit()` restarts its
    /// scan at `endpos.col`, so `/o\+` over `fooo` is one match, not three.
    pub fn match_spans(&self, text: &str) -> Vec<(usize, usize)> {
        if self.pos_constraints.is_empty() {
            return match &self.regex {
                CompiledRegex::Fast(re) => re
                    .captures_iter(text)
                    .map(|caps| self.span(&Captures::Fast(caps)))
                    .collect(),
                CompiledRegex::Backref(re) => re
                    .captures_iter(text)
                    .filter_map(|c| c.ok())
                    .map(|caps| self.span(&Captures::Backref(caps)))
                    .collect(),
            };
        }
        let mut out = Vec::new();
        let mut pos = 0;
        while let Some(caps) = self.captures_at(text, pos) {
            let m0 = caps.get(0).expect("group 0 always matches");
            let next = if m0.end() > pos { m0.end() } else { pos + 1 };
            out.push(self.span(&caps));
            pos = next;
            while pos < text.len() && !text.is_char_boundary(pos) {
                pos += 1;
            }
            if pos > text.len() {
                break;
            }
        }
        out
    }
}

/// Compile a Vim pattern using the historical ASCII-only `\k`/`\K` classes.
/// Real production callers should use [`compile_with_keyword_class`]
/// instead, threading the current `'iskeyword'` setting through — this is
/// kept only for this module's own unit tests.
#[cfg(test)]
pub fn compile(
    pattern: &str,
    ignorecase: bool,
    smartcase: bool,
    smartcase_applies: bool,
    last_sub: &str,
    visual_range: Option<(usize, usize)>,
) -> Result<Compiled, String> {
    compile_with_keyword_class(
        pattern,
        ignorecase,
        smartcase,
        smartcase_applies,
        last_sub,
        visual_range,
        ("0-9A-Za-z_", "A-Za-z_"),
        true,
    )
}

/// Compile a Vim pattern against the current `'ignorecase'` / `'smartcase'`
/// settings. `keyword_classes` is `(keyword_class, keyword_class_no_digits)`
/// — the `'iskeyword'`-derived `[...]`-body fragments `\k`/`\K` expand to,
/// bundled into one param to stay under clippy's argument-count limit. The
/// host's [`crate::HostContext`] is the intended source for these two, not
/// this module.
///
/// `magic` is the current `'magic'` setting — the *starting* magic
/// level for the pattern before any inline `\v`/`\V`/`\m`/`\M` override.
/// `true` → [`Magic::Magic`] (Vim's own default), `false` → [`Magic::NoMagic`]
/// (`:h 'nomagic'`: only `^`/`$` stay special unescaped; `.`, `*`, `[`, `~`
/// become literal unless backslash-escaped, which is exactly what
/// [`Magic::NoMagic`]'s `bare_special` arm already encodes).
#[allow(clippy::too_many_arguments)]
pub fn compile_with_keyword_class(
    pattern: &str,
    ignorecase: bool,
    smartcase: bool,
    smartcase_applies: bool,
    last_sub: &str,
    visual_range: Option<(usize, usize)>,
    keyword_classes: (&str, &str),
    magic: bool,
) -> Result<Compiled, String> {
    let (keyword_class, keyword_class_no_digits) = keyword_classes;
    if pattern.is_empty() {
        return Err("E35: No previous regular expression".to_string());
    }
    let initial_magic = if magic { Magic::Magic } else { Magic::NoMagic };
    let t = translate_with_keyword_class(
        pattern,
        initial_magic,
        last_sub,
        keyword_class,
        keyword_class_no_digits,
    )?;
    let case_insensitive = match t.case_override {
        Some(CaseOverride::Ignore) => true,
        Some(CaseOverride::Match) => false,
        None => ignorecase && !(smartcase && smartcase_applies && pat_has_uppercase(pattern)),
    };
    // `t.spans_lines` is set directly by `Translator` at each emission point
    // that lets a match reach across a line boundary (the atom-level `\n`,
    // every `\_`-prefixed atom/class, a literal `\n` inside a `[...]`
    // collection, or `\%d10`'s character-code literal) — not inferred from
    // the translated text, since a bare negated class/collection now also
    // writes `\n` into its own output (to *exclude* it) without spanning
    // lines at all.
    let spans_lines = t.spans_lines;
    let src = format!("(?m{}){}", if case_insensitive { "i" } else { "" }, t.regex);
    let regex = if t.has_backref || t.has_lookaround {
        match fancy_regex::Regex::new(&src) {
            Ok(re) => CompiledRegex::Backref(re),
            Err(e) => return Err(format!("E383: Invalid pattern: {pattern} ({e})")),
        }
    } else {
        match regex::Regex::new(&src) {
            Ok(re) => CompiledRegex::Fast(re),
            Err(e) => return Err(format!("E383: Invalid pattern: {pattern} ({e})")),
        }
    };
    Ok(Compiled {
        regex,
        span_group: t.span_group,
        group_map: t.group_map,
        pos_constraints: t.pos_constraints,
        visual_range,
        spans_lines,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tr(p: &str) -> String {
        translate(p, Magic::Magic, "").expect("translates").regex
    }

    #[test]
    fn plain_text_is_literal() {
        assert_eq!(tr("foo"), "foo");
    }

    #[test]
    fn caret_anchors_only_at_start() {
        assert_eq!(tr("^foo"), "^foo");
        assert_eq!(tr("a^b"), "a\\^b");
    }

    #[test]
    fn dollar_anchors_only_at_end() {
        assert_eq!(tr("foo$"), "foo$");
        assert_eq!(tr("a$b"), "a\\$b");
        assert_eq!(tr("a$\\|b"), "a$|b");
    }

    #[test]
    fn word_boundaries() {
        assert_eq!(tr("\\<foo\\>"), "\\bfoo\\b");
    }

    #[test]
    fn magic_dot_and_star() {
        assert_eq!(tr("a.c"), "a.c");
        assert_eq!(tr("ab*c"), "ab*c");
        assert_eq!(tr("a\\.c"), "a\\.c");
    }

    #[test]
    fn escaped_quantifiers() {
        assert_eq!(tr("a\\+"), "a+");
        assert_eq!(tr("a\\?"), "a?");
        assert_eq!(tr("a\\="), "a?");
        // Bare `+` is a literal in magic mode.
        assert_eq!(tr("a+"), "a\\+");
    }

    #[test]
    fn braces_and_non_greedy() {
        assert_eq!(tr("a\\{2}"), "a{2}");
        assert_eq!(tr("a\\{2,3}"), "a{2,3}");
        assert_eq!(tr("a\\{2,3\\}"), "a{2,3}");
        assert_eq!(tr("a\\{-}"), "a*?");
        assert_eq!(tr("a\\{-1,}"), "a{1,}?");
        assert_eq!(tr("a\\{}"), "a*");
    }

    #[test]
    fn groups_and_alternation() {
        assert_eq!(tr("\\(foo\\)"), "(foo)");
        assert_eq!(tr("foo\\|bar"), "foo|bar");
        assert_eq!(tr("\\%(foo\\)"), "(?:foo)");
        // Bare parens/pipe are literals in magic mode.
        assert_eq!(tr("(a)"), "\\(a\\)");
        assert_eq!(tr("a|b"), "a\\|b");
    }

    #[test]
    fn very_magic() {
        assert_eq!(tr("\\v(a|b)+"), "(a|b)+");
        assert_eq!(tr("\\vo+"), "o+");
        assert_eq!(tr("\\v\\(a\\)"), "\\(a\\)");
        assert_eq!(tr("\\v<foo>"), "\\bfoo\\b");
    }

    #[test]
    fn very_nomagic() {
        assert_eq!(tr("\\Va.c"), "a\\.c");
        assert_eq!(tr("\\Va*"), "a\\*");
    }

    #[test]
    fn nomagic() {
        assert_eq!(tr("\\Ma.c"), "a\\.c");
        assert_eq!(tr("\\M^a$"), "^a$");
    }

    /// RED against unfixed `develop`: before the `push_toggled_special`
    /// fix, an escaped `.`/`*`/`^`/`$` under `nomagic`/`\V` fell through to
    /// the generic `push_literal` fallback regardless of magic level, so
    /// `\.` under `nomagic` produced a *literal* dot instead of "matches any
    /// character" (`:h magic`'s "\." row under the 'nomagic' column) — the
    /// opposite of `:h 'magic'`'s documented escape-toggle rule.
    #[test]
    fn nomagic_escaped_dot_and_star_toggle_back_to_special() {
        assert_eq!(tr("\\Ma\\.c"), "a.c");
        assert_eq!(tr("\\Mab\\*c"), "ab*c");
    }

    #[test]
    fn very_nomagic_escaped_dollar_toggles_back_to_anchor() {
        // `:h magic`'s table: under `\V`, bare `$` is literal but `\$` is
        // the end-of-line anchor (unlike `\M`, where bare `$` is already
        // the anchor).
        assert_eq!(tr("\\Vab$"), "ab\\$");
        assert_eq!(tr("\\Vab\\$"), "ab$");
    }

    #[test]
    fn character_classes() {
        assert_eq!(tr("\\d\\+"), "[0-9]+");
        // `\w` is fixed ASCII per real Vim (`:h /\w` — unlike `\k`, it does
        // *not* depend on `'iskeyword'`), and stays that way here too.
        assert_eq!(tr("\\w"), "[0-9A-Za-z_]");
        assert_eq!(tr("\\s"), "[ \\t]");
        // Negated: excludes `\n` too, so a bare `\S` never crosses a line
        // boundary once matched against a multi-line pool (only `\_S`
        // does, via its own `(?:…|\n)` wrapper).
        assert_eq!(tr("\\S"), "[^ \\t\\n]");
        // The bare `translate`/`tr` helper (used by every other test in
        // this file) fixes `\k`/`\K` at the historical ASCII class,
        // deliberately: those two are the ones this module can't get right
        // on its own, since real Vim ties them to `'iskeyword'` — see
        // `keyword_class_is_unicode_aware_with_the_default_iskeyword` below
        // for the actual `'iskeyword'`-driven behavior.
        assert_eq!(tr("\\k"), "[0-9A-Za-z_]");
        assert_eq!(tr("\\K"), "[A-Za-z_]");
    }

    #[test]
    fn keyword_class_is_caller_supplied_and_unicode_aware() {
        // `\k`'s regex class comes entirely from the `keyword_classes` the
        // caller passes in, not a hardcoded ASCII fallback — a host whose
        // `'iskeyword'` makes every Unicode alphabetic character a keyword
        // char (Vim's own default, `@,48-57,_,192-255`) gets that behavior
        // just by supplying a Unicode-aware class body here.
        let k = "\\p{Alphabetic}0-9_";
        let big_k = "\\p{Alphabetic}_";
        let c =
            compile_with_keyword_class("\\k\\+", false, false, true, "", None, (k, big_k), true)
                .unwrap();
        assert!(c.is_match("café"));
        assert!(c.is_match("Ñandú"));
        assert!(c.is_match("北京"));
        // `\K` excludes digits, matching the caller-supplied class body.
        let c_big =
            compile_with_keyword_class("\\K\\+", false, false, true, "", None, (k, big_k), true)
                .unwrap();
        assert!(c_big.is_match("café"));
        assert!(!c_big.is_match("42"));
    }

    #[test]
    fn collections() {
        assert_eq!(tr("[bc]a"), "[bc]a");
        // A negated collection excludes `\n` too, for the same
        // never-crosses-a-line-bare reason as the negated single-letter
        // classes above — only `\_[^...]` does, via its own wrapper.
        assert_eq!(tr("[^abc]"), "[^\\nabc]");
        assert_eq!(tr("[]a]"), "[\\]a]");
        assert_eq!(tr("[a-z]"), "[a-z]");
        // Unterminated `[` is a literal bracket.
        assert_eq!(tr("[abc"), "\\[abc");
    }

    #[test]
    fn escapes() {
        assert_eq!(tr("a\\nb"), "a\\nb");
        assert_eq!(tr("a\\tb"), "a\\tb");
    }

    #[test]
    fn case_overrides() {
        let t = translate("\\cfoo", Magic::Magic, "").unwrap();
        assert_eq!(t.regex, "foo");
        assert_eq!(t.case_override, Some(CaseOverride::Ignore));
        let t = translate("\\CFOO", Magic::Magic, "").unwrap();
        assert_eq!(t.case_override, Some(CaseOverride::Match));
    }

    #[test]
    fn zs_wraps_the_kept_tail() {
        let t = translate("foo\\zsbar", Magic::Magic, "").unwrap();
        assert_eq!(t.regex, "foo(bar)");
        assert_eq!(t.span_group, Some(1));
    }

    #[test]
    fn ze_wraps_the_kept_head() {
        let t = translate("foo\\zebar", Magic::Magic, "").unwrap();
        assert_eq!(t.regex, "(foo)bar");
        assert_eq!(t.span_group, Some(1));
    }

    #[test]
    fn zs_and_ze_together() {
        let t = translate("a\\zsb\\zec", Magic::Magic, "").unwrap();
        assert_eq!(t.regex, "a(b)c");
        assert_eq!(t.span_group, Some(1));
    }

    #[test]
    fn zs_renumbers_user_groups() {
        let t = translate("\\(a\\)\\zs\\(b\\)", Magic::Magic, "").unwrap();
        assert_eq!(t.regex, "(a)((b))");
        assert_eq!(t.span_group, Some(2));
        // Vim group 1 → Rust 1, Vim group 2 → Rust 3.
        assert_eq!(t.group_map, vec![0, 1, 3]);
    }

    #[test]
    fn tilde_expands_to_last_substitute() {
        let t = translate("~x", Magic::Magic, "a.b").unwrap();
        assert_eq!(t.regex, "a\\.bx");
        // Escaped `\~` stays literal.
        assert_eq!(tr("\\~"), "\\~");
    }

    #[test]
    fn backrefs_translate_to_rust_backref_syntax() {
        let t = translate("\\(foo\\)\\1", Magic::Magic, "").unwrap();
        assert_eq!(t.regex, "(foo)\\1");
        assert!(t.has_backref);
    }

    #[test]
    fn backref_renumbers_with_zs_injected_group() {
        // `\zs` injects a group ahead of the user's `\(b\)`, shifting its
        // Rust group number from 1 to 2 — the backreference must follow.
        // (No `\ze`, so the injected group's close defaults to the pattern's
        // end and wraps the backref too — that's correct: the reported span
        // starts at `\zs` and runs to the natural end of the match.)
        let t = translate("\\zs\\(b\\)\\1", Magic::Magic, "").unwrap();
        assert_eq!(t.regex, "((b)\\2)");
        assert_eq!(t.group_map, vec![0, 2]);
    }

    #[test]
    fn backref_matches_repeated_text() {
        // `/\(foo\)\1` must match "foofoo" — not stop at the first "foo",
        // and not treat `\1` as a literal "1".
        let c = compile("\\(foo\\)\\1", false, false, true, "", None).unwrap();
        let text = "foo foofoo";
        let caps = c.captures(text).expect("matches foofoo");
        let (s, e) = c.span(&caps);
        assert_eq!(&text[s..e], "foofoo");
        assert_eq!(s, 4);
    }

    #[test]
    fn backref_does_not_match_mismatched_repeat() {
        let c = compile("\\(foo\\)\\1", false, false, true, "", None).unwrap();
        assert!(!c.is_match("foobar"));
    }

    #[test]
    fn nested_group_backref() {
        // `\2` refers to the inner `\(b\)`; requires "ab" immediately
        // followed by another "b".
        let c = compile("\\(a\\(b\\)\\)\\2", false, false, true, "", None).unwrap();
        assert!(c.is_match("abb"));
        assert!(!c.is_match("aba"));
    }

    #[test]
    fn backref_used_twice() {
        let c = compile("\\(a\\)\\1\\1", false, false, true, "", None).unwrap();
        assert!(c.is_match("aaa"));
        assert!(!c.is_match("aab"));
    }

    #[test]
    fn backref_to_zero_translates_to_a_literal_digit() {
        // `\0` is not a valid pattern-atom backreference in Vim (only `:s`
        // replacement text gives `\0` that meaning) — it must not panic.
        // Falls back to the existing "unrecognised escape → literal char" rule.
        let t = translate("\\(a\\)\\0", Magic::Magic, "").unwrap();
        assert_eq!(t.regex, "(a)0");
        assert!(!t.has_backref);
    }

    #[test]
    fn backref_to_undefined_group_fails_rather_than_panics() {
        // Only one group is defined; `\2` has nothing to refer to.
        let err = compile("\\(a\\)\\2", false, false, true, "", None).unwrap_err();
        assert!(err.contains("Invalid pattern"), "{err}");
    }

    // Look-around routes through `fancy_regex` instead of being rejected —
    // one test per form, plus an end-to-end `compile()` case proving the
    // translated regex actually matches/rejects the right text.

    #[test]
    fn lookahead_positive_wraps_the_preceding_group() {
        let t = translate("\\vfoo(bar)@=", Magic::Magic, "").unwrap();
        assert_eq!(t.regex, "foo(?=(bar))");
        assert!(t.has_lookaround);
    }

    #[test]
    fn lookahead_negative() {
        assert_eq!(tr("\\vfoo(bar)@!"), "foo(?!(bar))");
    }

    #[test]
    fn lookbehind_positive() {
        assert_eq!(tr("\\v(foo)@<=bar"), "(?<=(foo))bar");
    }

    #[test]
    fn lookbehind_negative() {
        assert_eq!(tr("\\v(foo)@<!bar"), "(?<!(foo))bar");
    }

    #[test]
    fn lookaround_in_magic_mode_backslash_form() {
        assert_eq!(tr("foo\\(bar\\)\\@="), "foo(?=(bar))");
    }

    #[test]
    fn lookahead_requires_a_preceding_atom() {
        assert!(translate("\\@=", Magic::Magic, "").is_err());
    }

    #[test]
    fn lookahead_after_a_bare_quantifier_fails_to_compile_not_silently_wrong() {
        // `last_atom_start` isn't updated by a bare `\+`/`*`/
        // `\=` quantifier, so a look-around stacked directly after one
        // (`x\+\@=`) doesn't wrap the quantified atom `x\+` the way
        // `\(x\)\+\@=` would — it re-points at the quantifier's own output
        // offset and wraps just the `+`, producing `x(?=+)`. Real Vim
        // rejects this shape outright (`piece = atom multi?`, so `\@=` can't
        // follow another multi: E61 "Nested *"), which this translator
        // doesn't proactively detect. But `translate()` succeeding here is
        // still safe: `(?=+)` is not a valid `fancy_regex` pattern (a
        // look-around needs something other than a bare quantifier inside
        // it), so `compile()` — the layer every caller actually goes
        // through — rejects it with a clear "Invalid pattern" error rather
        // than silently matching the wrong text. Confusing message for
        // valid-ish-looking syntax, but still rejection, never fallback.
        let t = translate("x\\+\\@=", Magic::Magic, "").expect("translation itself succeeds");
        assert_eq!(t.regex, "x(?=+)");
        let err = compile("x\\+\\@=", false, false, true, "", None).unwrap_err();
        assert!(err.contains("Invalid pattern"), "{err}");
    }

    #[test]
    fn lookaround_atomic_group_is_rejected_with_a_clear_message() {
        let err = translate("\\(foo\\)\\@>", Magic::Magic, "").unwrap_err();
        assert!(err.contains("atomic group"), "{err}");
    }

    #[test]
    fn lookahead_matches_without_consuming() {
        // `foo(?=bar)` matches the "foo" in "foobar" but not in "foobaz" —
        // the lookahead is zero-width, so the reported match is just "foo".
        let c = compile("foo\\(bar\\)\\@=", false, false, true, "", None).unwrap();
        let caps = c.captures("xx foobar").expect("matches");
        let (s, e) = c.span(&caps);
        assert_eq!(&"xx foobar"[s..e], "foo");
        assert!(!c.is_match("xx foobaz"));
    }

    #[test]
    fn lookahead_negative_excludes_the_match() {
        let c = compile("foo\\(bar\\)\\@!", false, false, true, "", None).unwrap();
        assert!(c.is_match("foobaz"));
        assert!(!c.is_match("foobar"));
    }

    #[test]
    fn lookbehind_positive_requires_preceding_text() {
        let c = compile("\\(foo\\)\\@<=bar", false, false, true, "", None).unwrap();
        assert!(c.is_match("foobar"));
        assert!(!c.is_match("bazbar"));
    }

    #[test]
    fn lookbehind_negative_excludes_preceding_text() {
        let c = compile("\\(foo\\)\\@<!bar", false, false, true, "", None).unwrap();
        assert!(c.is_match("bazbar"));
        assert!(!c.is_match("foobar"));
    }

    #[test]
    fn lookaround_group_still_backreferenceable() {
        // Vim numbers `\(...\)` groups by position regardless of whether
        // they end up inside a look-around, so `\1` after `\(foo\)\@=\1`
        // must still resolve to the lookahead's own captured text.
        let t = translate("\\(foo\\)\\@=foo", Magic::Magic, "").unwrap();
        assert_eq!(t.regex, "(?=(foo))foo");
        assert!(!t.has_backref);
    }

    #[test]
    fn lookaround_renumbers_zs_offsets_inside_the_wrapped_group() {
        // `\zs` sits *inside* the group that `\@=` wraps — the injected
        // `(?=`/closing `)` must shift the `\zs` capture-group offset that
        // `translate()` later inserts around it, or the reported span lands
        // on the wrong bytes.
        let t = translate("\\(a\\zsb\\)\\@=", Magic::Magic, "").unwrap();
        assert_eq!(t.regex, "(?=(a(b)))");
        assert_eq!(t.span_group, Some(2));
        // Vim group 1 (the user's `\(...\)`) still maps to the outer capture
        // even though it's now nested inside a non-capturing lookahead.
        assert_eq!(t.group_map, vec![0, 1]);
    }

    // `\_x` — cross-line character classes. The whole buffer is
    // matched as one string with `(?m)` set (see `compile`), so "cross-line"
    // just means "also accept the embedded `\n`".

    #[test]
    fn underscore_dot_matches_newline() {
        assert_eq!(tr("\\_."), "(?:.|\\n)");
        let c = compile("a\\_.b", false, false, true, "", None).unwrap();
        assert!(c.is_match("a\nb"));
        assert!(c.is_match("axb"));
    }

    #[test]
    fn underscore_class_matches_newline() {
        assert_eq!(tr("\\_s"), "(?:[ \\t]|\\n)");
        let c = compile("a\\_s\\+b", false, false, true, "", None).unwrap();
        assert!(c.is_match("a \t\nb"));
    }

    #[test]
    fn underscore_collection_matches_newline() {
        assert_eq!(tr("\\_[abc]"), "(?:[abc]|\\n)");
        let c = compile("x\\_[abc]y", false, false, true, "", None).unwrap();
        assert!(c.is_match("x\ny"));
        assert!(c.is_match("xay"));
        assert!(!c.is_match("xzy"));
    }

    #[test]
    fn underscore_caret_and_dollar_are_anchors_anywhere() {
        // Unlike bare `^`/`$`, `\_^`/`\_$` are documented as usable anywhere
        // in the pattern, not just at the very start/end.
        assert_eq!(tr("a\\_^b"), "a^b");
        assert_eq!(tr("a\\_$b"), "a$b");
    }

    #[test]
    fn underscore_unknown_atom_is_rejected() {
        assert!(translate("\\_q", Magic::Magic, "").is_err());
    }

    #[test]
    fn spans_lines_is_set_for_a_literal_backslash_n() {
        let c = compile("foo\\nbar", false, false, true, "", None).unwrap();
        assert!(c.spans_lines);
        assert!(c.is_match("foo\nbar"));
    }

    #[test]
    fn spans_lines_is_set_for_underscore_atoms_and_classes() {
        assert!(
            compile("a\\_.b", false, false, true, "", None)
                .unwrap()
                .spans_lines
        );
        assert!(
            compile("a\\_sb", false, false, true, "", None)
                .unwrap()
                .spans_lines
        );
        assert!(
            compile("a\\_[xyz]b", false, false, true, "", None)
                .unwrap()
                .spans_lines
        );
    }

    #[test]
    fn spans_lines_is_unset_for_a_plain_pattern() {
        assert!(
            !compile("foobar", false, false, true, "", None)
                .unwrap()
                .spans_lines
        );
        // `\_^`/`\_$` don't themselves introduce a `\n` into the regex —
        // they're just anchors usable outside their usual position.
        assert!(
            !compile("a\\_^b", false, false, true, "", None)
                .unwrap()
                .spans_lines
        );
    }

    #[test]
    fn spans_lines_is_unset_for_negated_classes_and_collections() {
        // The negated-class/collection fix writes `\n` into the *excluded*
        // set itself (so a bare `\S`/`[^abc]` can't cross a line) — that
        // must not be mistaken for a pattern that spans lines.
        assert!(
            !compile("a\\Sb", false, false, true, "", None)
                .unwrap()
                .spans_lines
        );
        assert!(
            !compile("a[^xyz]b", false, false, true, "", None)
                .unwrap()
                .spans_lines
        );
    }

    #[test]
    fn negated_class_does_not_match_newline() {
        // Only `\_S` crosses a line boundary — bare `\S` must not, even
        // though its Rust translation is `[^ \t]`-shaped.
        let c = compile("a\\Sb", false, false, true, "", None).unwrap();
        assert!(c.is_match("aXb"));
        assert!(!c.is_match("a\nb"));
    }

    #[test]
    fn negated_collection_does_not_match_newline() {
        let c = compile("a[^xyz]b", false, false, true, "", None).unwrap();
        assert!(c.is_match("aXb"));
        assert!(!c.is_match("a\nb"));
    }

    #[test]
    fn underscore_negated_class_and_collection_still_match_newline() {
        // `\_`-prefixed forms are exactly the ones that should still cross
        // a line boundary, negated or not.
        let c = compile("a\\_Sb", false, false, true, "", None).unwrap();
        assert!(c.is_match("a\nb"));
        let c = compile("a\\_[^xyz]b", false, false, true, "", None).unwrap();
        assert!(c.is_match("a\nb"));
    }

    #[test]
    fn buffer_anchors() {
        assert_eq!(tr("\\%^foo"), "\\Afoo");
        assert_eq!(tr("foo\\%$"), "foo\\z");
    }

    // `\%d123` / `\%x2a` — decimal/hex character-code literals.

    #[test]
    fn percent_d_decimal_char_code() {
        // 65 = 'A'
        assert_eq!(tr("\\%d65"), "A");
    }

    #[test]
    fn percent_x_hex_char_code() {
        // 0x2a = '*', which must come out escaped since it's regex-special.
        assert_eq!(tr("\\%x2a"), "\\*");
    }

    #[test]
    fn percent_x_reads_at_most_two_hex_digits() {
        // `\%x412` is codepoint 0x41 ('A') followed by a literal '2'.
        assert_eq!(tr("\\%x412"), "A2");
    }

    #[test]
    fn percent_d_requires_a_digit() {
        assert!(translate("\\%dx", Magic::Magic, "").is_err());
    }

    // `\%23l` / `\%23c` — absolute line/column position assertions,
    // applied as a post-match filter (`Compiled::pos_ok`) since neither
    // `regex` nor `fancy_regex` has an "absolute line number" primitive.

    #[test]
    fn percent_l_restricts_match_to_that_line() {
        let c = compile("\\%2lfoo", false, false, true, "", None).unwrap();
        let text = "foo\nfoo\nfoo";
        // Only line 2's "foo" (bytes 4..7) satisfies `\%2l`.
        let caps = c.captures(text).expect("matches on line 2");
        let (s, e) = c.span(&caps);
        assert_eq!((s, e), (4, 7));
        assert_eq!(c.match_spans(text), vec![(4, 7)]);
    }

    #[test]
    fn percent_lt_and_gt_line_comparators() {
        let text = "foo\nfoo\nfoo";
        let before = compile("\\%<2lfoo", false, false, true, "", None).unwrap();
        assert_eq!(before.match_spans(text), vec![(0, 3)]);
        let after = compile("\\%>2lfoo", false, false, true, "", None).unwrap();
        assert_eq!(after.match_spans(text), vec![(8, 11)]);
    }

    #[test]
    fn percent_c_restricts_match_to_that_column() {
        // Column is 1-indexed and byte-based; "xfoo" has 'f' at column 2.
        let c = compile("\\%2cfoo", false, false, true, "", None).unwrap();
        assert!(c.is_match("xfoo"));
        assert!(!c.is_match("xxfoo"));
    }

    #[test]
    fn percent_l_with_no_matching_line_reports_no_match() {
        let c = compile("\\%99lfoo", false, false, true, "", None).unwrap();
        assert!(!c.is_match("foo\nfoo"));
    }

    // `\%V` — restrict the match to the last Visual selection, given
    // to `compile` as a byte range (the engine, not `vim_regex`, knows what
    // the last selection was).

    #[test]
    fn percent_v_restricts_match_to_the_visual_range() {
        let text = "foo bar foo";
        // Only the first "foo" (bytes 0..3) falls inside [0, 7).
        let c = compile("\\%Vfoo", false, false, true, "", Some((0, 7))).unwrap();
        assert_eq!(c.match_spans(text), vec![(0, 3)]);
    }

    #[test]
    fn percent_v_with_no_visual_range_never_matches() {
        let c = compile("\\%Vfoo", false, false, true, "", None).unwrap();
        assert!(!c.is_match("foo"));
    }

    // `\&` and `\%[...]` stay rejected (no faithful translation exists
    // in either regex crate) but with a clearer message than before.

    #[test]
    fn branch_concat_is_rejected_with_a_clear_message() {
        let err = translate("foo\\&bar", Magic::Magic, "").unwrap_err();
        assert!(err.contains("\\&"), "{err}");
    }

    #[test]
    fn optional_sequence_is_rejected_with_a_clear_message() {
        let err = translate("r\\%[ead]", Magic::Magic, "").unwrap_err();
        assert!(err.contains("\\%[...]"), "{err}");
    }

    #[test]
    fn smartcase_uppercase_detection_skips_escapes() {
        assert!(!pat_has_uppercase("foo"));
        assert!(pat_has_uppercase("Foo"));
        // `\S` is an escape, not an uppercase letter.
        assert!(!pat_has_uppercase("\\Sfoo"));
        assert!(pat_has_uppercase("\\SfoO"));
    }

    #[test]
    fn compile_applies_smartcase_only_when_it_applies() {
        // ignorecase + smartcase, lowercase pattern → insensitive
        let c = compile("foo", true, true, true, "", None).unwrap();
        assert!(c.is_match("FOO"));
        // uppercase in pattern → sensitive
        let c = compile("Foo", true, true, true, "", None).unwrap();
        assert!(!c.is_match("FOO"));
        // `*` sets smartcase_applies = false → stays insensitive
        let c = compile("Foo", true, true, false, "", None).unwrap();
        assert!(c.is_match("FOO"));
    }

    #[test]
    fn compile_rejects_invalid_pattern() {
        let err = compile("a\\{2,1}", false, false, true, "", None).unwrap_err();
        assert!(err.contains("Invalid pattern"), "{err}");
    }

    #[test]
    fn multiline_flag_is_on_so_anchors_are_per_line() {
        let c = compile("^b", false, false, true, "", None).unwrap();
        assert!(c.is_match("a\nb"));
    }

    // ── `'magic'` setting ─────────────────────────────────────────────────
    //
    // These exercise `compile_with_keyword_class`'s `magic: bool` param
    // directly (not the inline `\v`/`\V`/`\m`/`\M` overrides) — i.e. the
    // *setting*, with no per-pattern override in the pattern text itself.

    #[test]
    fn magic_setting_off_makes_dot_and_star_literal() {
        let k = "0-9A-Za-z_";
        let c =
            compile_with_keyword_class("a.c", false, false, true, "", None, (k, k), false).unwrap();
        assert!(c.is_match("a.c"));
        assert!(!c.is_match("abc"), "bare '.' must be literal under nomagic");
        let c = compile_with_keyword_class("ab*c", false, false, true, "", None, (k, k), false)
            .unwrap();
        assert!(c.is_match("ab*c"));
        assert!(!c.is_match("ac"), "bare '*' must be literal under nomagic");
    }

    #[test]
    fn magic_setting_off_still_special_when_escaped() {
        // `\.`/`\*` toggle *back* to special even under nomagic (`:h
        // 'magic'`): the backslash always toggles, regardless of the
        // current level.
        let k = "0-9A-Za-z_";
        let c = compile_with_keyword_class("a\\.c", false, false, true, "", None, (k, k), false)
            .unwrap();
        assert!(
            c.is_match("abc"),
            "escaped '.' must be special under nomagic"
        );
    }

    #[test]
    fn magic_setting_off_keeps_anchors_special() {
        // `^`/`$` stay bare-special regardless of `'magic'`.
        let k = "0-9A-Za-z_";
        let c = compile_with_keyword_class("^ab$", false, false, true, "", None, (k, k), false)
            .unwrap();
        assert!(c.is_match("ab"));
        assert!(!c.is_match("xab"));
    }

    #[test]
    fn magic_setting_on_is_the_existing_default_behaviour() {
        let k = "0-9A-Za-z_";
        let c =
            compile_with_keyword_class("a.c", false, false, true, "", None, (k, k), true).unwrap();
        assert!(c.is_match("abc"), "bare '.' must be special under magic");
    }

    #[test]
    fn escape_vim_literal_is_magic_aware() {
        // Under `magic`, `.`/`*`/`~`/`[` need escaping to stay literal.
        assert_eq!(escape_vim_literal("a.b*c", true), "a\\.b\\*c");
        // Under `nomagic`, those four are already literal — escaping them
        // would wrongly toggle them special, so they must NOT be escaped;
        // only the anchors/delimiter are.
        assert_eq!(escape_vim_literal("a.b*c", false), "a.b*c");
        assert_eq!(escape_vim_literal("a^b$c", false), "a\\^b\\$c");
    }
}
