//! `Ctrl-A`/`Ctrl-X`: find the first number at or after the cursor on the
//! current line and add/subtract `delta` — plain decimal, `0x`/`0X` hex,
//! `0b`/`0B` binary, a leading-zero octal run, and (`:h 'nrformats'`
//! `"alpha"`) a single ASCII letter, selected by [`HostContext::nrformats`].
//!
//! [`addsub_in_line`] is pure `str2nr`-style arithmetic over one line's
//! `&[char]`: no buffer, no cursor type, no undo, so it is unit-tested
//! directly below rather than only through the conformance corpus.
//! [`increment_number_at_cursor`] (Normal-mode `<C-a>`/`<C-x>`) and
//! [`addsub_on_line`] (its own per-line hook — also what the Visual-mode
//! `g<C-a>` progressive-increment slice calls once per selected line) are
//! the thin callers that turn its result into an [`Edit`] and land the
//! cursor on the replacement's last character.
//!
//! Vim's own arithmetic is **unsigned 64-bit plus a separate sign flag**,
//! which this mirrors to match its formatting: leading-zero handling
//! (`0099 - 1 = 0098`), octal-vs-binary/hex detection, hex-digit/`0X`
//! case preservation, and `u64` wraparound (`0x0 - 1 = 0xffffffffffffffff`).

use quadraui_text::{Edit, Effect, Pos, Range, TextBuffer};

use crate::engine::{HostContext, VimEngine};

/// Parsed `'nrformats'` (`:h 'nrformats'`): which numeric literal shapes
/// besides plain decimal `<C-a>`/`<C-x>` recognise. Unknown keywords in the
/// source list are ignored, matching Vim's own tolerance.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct NrFormats {
    bin: bool,
    oct: bool,
    hex: bool,
    alpha: bool,
}

impl NrFormats {
    fn from_list(list: &[String]) -> Self {
        let mut nf = Self {
            bin: false,
            oct: false,
            hex: false,
            alpha: false,
        };
        for item in list {
            match item.as_str() {
                "bin" => nf.bin = true,
                "octal" => nf.oct = true,
                "hex" => nf.hex = true,
                "alpha" => nf.alpha = true,
                _ => {}
            }
        }
        nf
    }
}

fn is_bin_digit(c: char) -> bool {
    c == '0' || c == '1'
}

/// Char at `i`, or `'\0'` past the end — mirrors C string indexing so the
/// ported bounds conditions below stay readable.
fn at(chars: &[char], i: usize) -> char {
    chars.get(i).copied().unwrap_or('\0')
}

/// Parsed shape of a numeric literal, as produced by Vim's `vim_str2nr()`.
struct ParsedNum {
    /// `Some('x' | 'X' | 'b' | 'B')` for a prefixed literal, `Some('0')` for
    /// octal, `None` for plain decimal.
    pre: Option<char>,
    /// Characters consumed, *including* any leading sign and prefix.
    len: usize,
    /// Magnitude, ignoring the sign.
    value: u64,
    /// The literal did not fit in a `u64` and was saturated to `u64::MAX`.
    overflow: bool,
}

/// Port of `vim_str2nr()`, limited to what [`addsub_in_line`] asks of it.
/// Parses at most `maxlen` characters starting at `start`.
fn str2nr(chars: &[char], start: usize, nf: NrFormats, maxlen: usize) -> ParsedNum {
    let end = (start + maxlen).min(chars.len());
    let get = |i: usize| -> char {
        if i < end {
            at(chars, i)
        } else {
            '\0'
        }
    };
    let mut i = start;
    if get(i) == '-' || get(i) == '+' {
        i += 1;
    }
    let mut pre = None;
    if get(i) == '0' {
        let c1 = get(i + 1);
        let prefixed = (nf.hex && (c1 == 'x' || c1 == 'X') && get(i + 2).is_ascii_hexdigit())
            || (nf.bin && (c1 == 'b' || c1 == 'B') && is_bin_digit(get(i + 2)));
        if prefixed {
            pre = Some(c1);
            i += 2;
        } else if nf.oct && c1 != '8' && c1 != '9' {
            // Octal only when every following digit is in 0..=7; a trailing
            // `8`/`9` makes the whole run decimal again.
            let mut j = i + 1;
            while ('0'..='7').contains(&get(j)) {
                j += 1;
            }
            if get(j) != '8' && get(j) != '9' {
                pre = Some('0');
            }
        }
    }
    let radix: u32 = match pre {
        Some('x') | Some('X') => 16,
        Some('b') | Some('B') => 2,
        Some('0') => 8,
        _ => 10,
    };
    let mut value: u64 = 0;
    let mut overflow = false;
    let mut any = false;
    while let Some(d) = get(i).to_digit(radix) {
        any = true;
        value = match value
            .checked_mul(radix as u64)
            .and_then(|v| v.checked_add(d as u64))
        {
            Some(v) => v,
            None => {
                overflow = true;
                u64::MAX
            }
        };
        i += 1;
    }
    if !any {
        // e.g. a bare `0x` with no hex digits — `pre` was never set in that
        // case, so this only happens on an empty run.
        return ParsedNum {
            pre: None,
            len: 0,
            value: 0,
            overflow: false,
        };
    }
    ParsedNum {
        pre,
        len: i - start,
        value,
        overflow,
    }
}

/// Port of Vim's `do_addsub()` for a single line.
///
/// `chars` is the line without its trailing newline, `cursor_col` the char
/// index the operation starts from, `delta` the signed amount (`<C-x>`
/// passes a negative value), and `sel` the length of the Visual-mode
/// selection on this line (`None` in Normal mode — the only caller today,
/// but kept so the Visual-mode slice's `g<C-a>` can drive this same
/// function per line).
///
/// Returns `(replace_start, replace_len, new_text)`, or `None` when there
/// is no number to change.
fn addsub_in_line(
    chars: &[char],
    cursor_col: usize,
    delta: i64,
    nf: NrFormats,
    sel: Option<usize>,
) -> Option<(usize, usize, String)> {
    if chars.is_empty() || delta == 0 {
        return None;
    }
    let visual = sel.is_some();
    let mut col = cursor_col.min(chars.len());

    if !visual {
        // Vim scans backwards over binary then hexadecimal digits so the
        // cursor can sit anywhere *inside* a `0x..`/`0b..` literal, then
        // rescans decimally when that overshot a plain decimal number.
        if nf.bin {
            while col > 0 && is_bin_digit(at(chars, col)) {
                col -= 1;
            }
        }
        if nf.hex {
            while col > 0 && at(chars, col).is_ascii_hexdigit() {
                col -= 1;
            }
        }
        let on_hex_prefix = |c: usize| {
            c > 0
                && (at(chars, c) == 'x' || at(chars, c) == 'X')
                && at(chars, c - 1) == '0'
                && at(chars, c + 1).is_ascii_hexdigit()
        };
        let on_bin_prefix = |c: usize| {
            c > 0
                && (at(chars, c) == 'b' || at(chars, c) == 'B')
                && at(chars, c - 1) == '0'
                && is_bin_digit(at(chars, c + 1))
        };
        if nf.bin && nf.hex && !on_hex_prefix(col) {
            // Binary/hex pattern overlap (`0b101` is also valid hex) — rescan.
            col = cursor_col.min(chars.len());
            while col > 0 && at(chars, col).is_ascii_digit() {
                col -= 1;
            }
        }
        if (nf.hex && on_hex_prefix(col)) || (nf.bin && on_bin_prefix(col)) {
            col -= 1;
        } else {
            // Search forward for a digit, then back to the start of its run.
            col = cursor_col.min(chars.len());
            while col < chars.len()
                && !at(chars, col).is_ascii_digit()
                && !(nf.alpha && at(chars, col).is_ascii_alphabetic())
            {
                col += 1;
            }
            while col > 0
                && at(chars, col - 1).is_ascii_digit()
                && !(nf.alpha && at(chars, col).is_ascii_alphabetic())
            {
                col -= 1;
            }
        }
    }

    let mut negative = false;
    let mut remaining = sel.unwrap_or(usize::MAX);
    if let Some(sel_len) = sel {
        // Confine the forward search to the selection.
        let pos_col = cursor_col;
        remaining = sel_len;
        while col < chars.len()
            && remaining > 0
            && !at(chars, col).is_ascii_digit()
            && !(nf.alpha && at(chars, col).is_ascii_alphabetic())
        {
            col += 1;
            remaining -= 1;
        }
        if remaining == 0 || col >= chars.len() {
            return None;
        }
        // Only a `-` that is itself selected acts as a sign.
        if col > pos_col && at(chars, col - 1) == '-' {
            negative = true;
        }
    }

    let firstdigit = at(chars, col);
    if !firstdigit.is_ascii_digit() && !(nf.alpha && firstdigit.is_ascii_alphabetic()) {
        return None;
    }

    if firstdigit.is_ascii_alphabetic() {
        // `:h nrformats`, "alpha": a single ASCII letter is its own
        // self-contained "number" — it increments/decrements within its
        // own case's a-z/A-Z range and *clamps* rather than wraps at
        // either end (`z<C-a>` stays `z`, `a<C-x>` stays `a`), unlike
        // every other format here, which wraps modulo its width. It has
        // no sign and no padding: a literal `-` right before it is never
        // consumed as part of it — `-a<C-a>` leaves the `-` untouched and
        // gives `-b`, not `-` + `0` (which would give `-a` unchanged) — so
        // this returns before the sign-consuming step below, which
        // applies only to the decimal/hex/bin formats.
        let base = if firstdigit.is_ascii_uppercase() {
            b'A'
        } else {
            b'a'
        } as i64;
        let pos = firstdigit as i64 - base;
        let new_pos = (pos + delta).clamp(0, 25);
        let new_ch = (base + new_pos) as u8 as char;
        return Some((col, 1, new_ch.to_string()));
    }

    if !visual && col > 0 && at(chars, col - 1) == '-' {
        col -= 1;
        negative = true;
        remaining = usize::MAX;
    }

    let maxlen = if visual {
        remaining.min(chars.len() - col)
    } else {
        chars.len() - col
    };
    let parsed = str2nr(chars, col, nf, maxlen);
    if parsed.len == 0 {
        return None;
    }
    let mut len = parsed.len;
    // A leading `-` is not part of a hex/octal/binary literal: leave it in
    // the buffer and rewrite only the digits (`-0x1<C-a>` -> `-0x2`).
    if !visual && parsed.pre.is_some() && negative {
        col += 1;
        len -= 1;
        negative = false;
    }

    let mut subtract = delta < 0;
    let amount = delta.unsigned_abs();
    if negative {
        subtract = !subtract;
    }
    let oldn = parsed.value;
    let mut n = if subtract {
        oldn.wrapping_sub(amount)
    } else {
        oldn.wrapping_add(amount)
    };
    if parsed.pre.is_none() {
        // Decimal wraps through zero into the opposite sign; the prefixed
        // formats just wrap modulo 2^64 (`0x0<C-x>` -> `0xffffffffffffffff`).
        if subtract {
            if n > oldn {
                n = 1u64.wrapping_add(!n);
                negative = !negative;
            }
        } else if n < oldn {
            n = !n;
            negative = !negative;
        }
        if n == 0 {
            negative = false;
        }
    }
    if parsed.overflow {
        // Vim leaves a literal too big for u64 saturated at u64::MAX.
        n = u64::MAX;
        negative = false;
    }

    // Take the case of the *last* alphabetic character in the literal —
    // that is how Vim decides `0xaB` -> `0xAC` but `0xAb` -> `0xac`.
    let mut hexupper = false;
    for c in chars.iter().skip(col).take(len) {
        if c.is_ascii_alphabetic() {
            hexupper = c.is_ascii_uppercase();
        }
    }

    let mut lead = String::new();
    let mut width = len;
    if negative {
        lead.push('-');
    }
    if let Some(p) = parsed.pre {
        lead.push('0');
        width -= 1;
        if p != '0' {
            lead.push(p);
            width -= 1;
        }
    }
    let digits = match parsed.pre {
        Some('b') | Some('B') => format!("{n:b}"),
        Some('0') => format!("{n:o}"),
        Some('x') | Some('X') if hexupper => format!("{n:X}"),
        Some('x') | Some('X') => format!("{n:x}"),
        _ => format!("{n}"),
    };
    width = width.saturating_sub(digits.chars().count());
    // Keep the total width by re-padding with zeros, unless that would
    // make the result look like an octal literal when 'nrformats'
    // includes octal.
    if firstdigit == '0' && !(nf.oct && parsed.pre.is_none()) {
        for _ in 0..width {
            lead.push('0');
        }
    }
    lead.push_str(&digits);
    Some((col, len, lead))
}

// ---------------------------------------------------------------------
// Thin callers: `addsub_in_line`'s result applied to a real buffer.
// ---------------------------------------------------------------------

/// Normal-mode `<C-a>`/`<C-x>`: finds the number at or after the cursor on
/// the current line and adds `delta` to it (negative for `<C-x>`). A no-op
/// (returns `Vec::new()`, same as every other command in this crate's
/// grammar that finds nothing to do) when the line has no number.
pub(crate) fn increment_number_at_cursor<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    delta: i64,
) -> Vec<Effect> {
    let pos = engine.primary_pos();
    let mut effects = vec![Effect::UndoGroupBegin];
    let hit = addsub_on_line(engine, buf, ctx, pos.line, pos.col, delta, None).is_some();
    effects.push(Effect::UndoGroupEnd);
    if hit {
        effects
    } else {
        Vec::new()
    }
}

/// One `do_addsub()` application on `line`, the per-line hook the Visual-
/// mode `g<C-a>` progressive-increment slice (`:h v_g_CTRL-A`) also drives
/// once per selected line.
///
/// `sel` is `Some(selected_len)` when driven from Visual mode — the search
/// for a digit is then confined to `selected_len` chars starting at `col`,
/// and a `-` immediately before the number only counts as a sign when it
/// is itself inside the selection (Vim: `vl<C-a>` on the `5` of `x -5`
/// yields `x -6`, not `x -4`).
///
/// Returns the column the replacement started at when the line changed, or
/// `None` when there is no number on the line to change. The caller owns
/// any undo grouping — a Visual-mode `<C-a>` spanning several lines groups
/// every line's edit as one undo step, not one per line.
pub(crate) fn addsub_on_line<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    line: usize,
    col: usize,
    delta: i64,
    sel: Option<usize>,
) -> Option<usize> {
    if line >= buf.line_count() {
        return None;
    }
    let line_text = buf.line(line)?;
    let chars: Vec<char> = line_text.chars().collect();
    let nf = NrFormats::from_list(&ctx.nrformats);
    let (start, len, new_text) = addsub_in_line(&chars, col, delta, nf, sel)?;

    let range = Range::new(Pos::new(line, start), Pos::new(line, start + len));
    buf.apply(Edit::delete(range)).ok()?;
    let new_len = new_text.chars().count();
    buf.apply(Edit::insert(Pos::new(line, start), new_text))
        .ok()?;

    engine.curswant = None;
    engine.set_primary_cursor(Pos::new(line, start + new_len.saturating_sub(1)));
    Some(start)
}

#[cfg(test)]
mod tests {
    use super::*;
    use quadraui_text::VecBuffer;

    fn nf(list: &[&str]) -> NrFormats {
        NrFormats::from_list(&list.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    fn chars(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    const DEFAULT: &[&str] = &["bin", "hex"];

    #[test]
    fn increments_a_plain_decimal_under_the_cursor() {
        let got = addsub_in_line(&chars("x 5 y"), 2, 1, nf(DEFAULT), None);
        assert_eq!(got, Some((2, 1, "6".to_string())));
    }

    #[test]
    fn finds_the_first_number_after_the_cursor() {
        let got = addsub_in_line(&chars("x 5 y"), 0, 1, nf(DEFAULT), None);
        assert_eq!(got, Some((2, 1, "6".to_string())));
    }

    #[test]
    fn no_number_after_the_cursor_is_none() {
        assert_eq!(addsub_in_line(&chars("5 x"), 2, 1, nf(DEFAULT), None), None);
    }

    #[test]
    fn decrementing_zero_goes_negative() {
        let got = addsub_in_line(&chars("x 0 y"), 2, -1, nf(DEFAULT), None);
        assert_eq!(got, Some((2, 1, "-1".to_string())));
    }

    #[test]
    fn decrementing_negative_one_crosses_back_through_zero() {
        let got = addsub_in_line(&chars("x -1 y"), 2, 1, nf(DEFAULT), None);
        assert_eq!(got, Some((2, 2, "0".to_string())));
    }

    #[test]
    fn a_leading_minus_is_consumed_as_sign_outside_visual_mode() {
        let got = addsub_in_line(&chars("x -5 y"), 2, 1, nf(DEFAULT), None);
        assert_eq!(got, Some((2, 2, "-4".to_string())));
    }

    #[test]
    fn hex_increments_in_hex_and_keeps_the_0x_prefix() {
        let got = addsub_in_line(&chars("0x0f"), 0, 1, nf(DEFAULT), None);
        assert_eq!(got, Some((0, 4, "0x10".to_string())));
    }

    #[test]
    fn hex_case_follows_the_last_alpha_digit() {
        let got = addsub_in_line(&chars("0xaB"), 0, 1, nf(DEFAULT), None);
        assert_eq!(got, Some((0, 4, "0xAC".to_string())));
    }

    #[test]
    fn hex_underflow_wraps_to_all_f() {
        let got = addsub_in_line(&chars("0x0"), 0, -1, nf(DEFAULT), None);
        assert_eq!(got, Some((0, 3, "0xffffffffffffffff".to_string())));
    }

    #[test]
    fn octal_is_decimal_without_octal_in_nrformats() {
        let got = addsub_in_line(&chars("007"), 0, 1, nf(DEFAULT), None);
        assert_eq!(got, Some((0, 3, "008".to_string())));
    }

    #[test]
    fn octal_increments_in_octal_when_enabled() {
        let got = addsub_in_line(&chars("007"), 0, 1, nf(&["bin", "octal", "hex"]), None);
        assert_eq!(got, Some((0, 3, "010".to_string())));
    }

    #[test]
    fn binary_increments_in_binary() {
        let got = addsub_in_line(&chars("0b101"), 0, 1, nf(DEFAULT), None);
        assert_eq!(got, Some((0, 5, "0b110".to_string())));
    }

    #[test]
    fn leading_zeros_keep_their_width() {
        let got = addsub_in_line(&chars("009"), 0, 1, nf(DEFAULT), None);
        assert_eq!(got, Some((0, 3, "010".to_string())));
    }

    #[test]
    fn decrement_keeps_leading_zero_width_too() {
        let got = addsub_in_line(&chars("0099"), 0, -1, nf(DEFAULT), None);
        assert_eq!(got, Some((0, 4, "0098".to_string())));
    }

    #[test]
    fn alpha_wraps_into_a_decimal_run_touching_a_word() {
        let got = addsub_in_line(&chars("foo9"), 0, 1, nf(DEFAULT), None);
        assert_eq!(got, Some((3, 1, "10".to_string())));
    }

    #[test]
    fn overflow_saturates_at_u64_max() {
        let got = addsub_in_line(&chars("99999999999999999999"), 0, 1, nf(DEFAULT), None);
        assert_eq!(got, Some((0, 20, "18446744073709551615".to_string())));
    }

    #[test]
    fn alpha_nrformat_increments_a_single_letter() {
        let got = addsub_in_line(&chars("a"), 0, 1, nf(&["alpha"]), None);
        assert_eq!(got, Some((0, 1, "b".to_string())));
    }

    #[test]
    fn alpha_clamps_rather_than_wraps() {
        let got = addsub_in_line(&chars("z"), 0, 1, nf(&["alpha"]), None);
        assert_eq!(got, Some((0, 1, "z".to_string())));
    }

    #[test]
    fn a_minus_before_a_single_letter_is_never_a_sign() {
        let got = addsub_in_line(&chars("-a"), 1, 1, nf(&["alpha"]), None);
        assert_eq!(got, Some((1, 1, "b".to_string())));
    }

    #[test]
    fn visual_selection_confines_the_search_and_only_a_selected_minus_is_a_sign() {
        // `vl<C-a>` starting on the `5` of `x -5`: the `-` sits before the
        // selection, so it's never consumed as a sign.
        let got = addsub_in_line(&chars("x -5"), 3, 1, nf(DEFAULT), Some(2));
        assert_eq!(got, Some((3, 1, "6".to_string())));
    }

    #[test]
    fn empty_line_has_nothing_to_change() {
        assert_eq!(addsub_in_line(&[], 0, 1, nf(DEFAULT), None), None);
    }

    #[test]
    fn zero_delta_is_a_no_op() {
        assert_eq!(addsub_in_line(&chars("5"), 0, 0, nf(DEFAULT), None), None);
    }

    // -------------------------------------------------------------
    // The thin buffer-facing callers.
    // -------------------------------------------------------------

    #[test]
    fn increment_number_at_cursor_edits_the_buffer_and_moves_the_cursor() {
        let mut buf = VecBuffer::from_text("x 5 y");
        let mut engine = VimEngine::new();
        let ctx = HostContext::default();
        let effects = increment_number_at_cursor(&mut engine, &mut buf, &ctx, 1);
        assert_eq!(buf.text(), "x 6 y");
        assert_eq!(engine.selections().primary().head, Pos::new(0, 2));
        assert!(effects.contains(&Effect::UndoGroupBegin));
    }

    #[test]
    fn increment_number_at_cursor_is_a_no_op_without_a_number() {
        let mut buf = VecBuffer::from_text("5 x");
        let mut engine = VimEngine::new();
        engine.set_primary_cursor(Pos::new(0, 2));
        let ctx = HostContext::default();
        let effects = increment_number_at_cursor(&mut engine, &mut buf, &ctx, 1);
        assert_eq!(buf.text(), "5 x");
        assert!(effects.is_empty());
    }

    #[test]
    fn addsub_on_line_lands_on_the_last_digit_of_a_multi_digit_result() {
        let mut buf = VecBuffer::from_text("x 100 y");
        let mut engine = VimEngine::new();
        let ctx = HostContext::default();
        let start = addsub_on_line(&mut engine, &mut buf, &ctx, 0, 0, 1, None);
        assert_eq!(start, Some(2));
        assert_eq!(buf.text(), "x 101 y");
        assert_eq!(engine.selections().primary().head, Pos::new(0, 4));
    }
}
