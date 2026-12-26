//! Auto-closing and surrounding pairs: VS Code's `editor.autoClosingBrackets`,
//! `editor.autoClosingQuotes`, `editor.autoClosingOvertype`,
//! `editor.autoClosingDelete` and `editor.autoSurround`, each switched by
//! its own [`HostContext`] flag.
//!
//! Typing an opener at every cursor inserts its closer too, when the
//! character after each cursor is whitespace, the line's end, or one of
//! VS Code's `autoClosingBefore` characters (and, for a quote, the
//! character before is not a word character). Typing a closer right before
//! a closer this module inserted steps over it instead of inserting a
//! second one, and `Backspace` between an opener and the closer it
//! auto-inserted deletes both. Typing an opener over non-empty selections
//! wraps each one in the pair instead of replacing it.
//!
//! The closers this module inserted are tracked in [`PairState`] and stay
//! eligible for type-over and delete-both only while the user keeps typing
//! or deleting: any other key, or a selection the host moved itself,
//! forgets them — VS Code's "auto" setting for both, which never steps over
//! or deletes a closer the user typed by hand.

use quadraui_text::{Edit, Pos, Range, Selection, Selections, TextBuffer};

use crate::engine::{
    insert_at_each_selection, shift_through, transform_each_selection_descending, CharClass,
    HostContext,
};

/// Bracket pairs `editor.autoClosingBrackets` covers.
pub(crate) const BRACKETS: &[(char, char)] = &[('(', ')'), ('[', ']'), ('{', '}')];

/// Quote pairs `editor.autoClosingQuotes` covers.
const QUOTES: &[(char, char)] = &[('"', '"'), ('\'', '\''), ('`', '`')];

/// VS Code's default `autoClosingBefore`: an opener auto-closes only when
/// the character after the cursor is one of these, whitespace, or the end
/// of the line.
const AUTO_CLOSE_BEFORE: &str = ";:.,=}])>";

/// The closers this module inserted, and the selections it left them
/// with, so a later key can tell whether the host moved the cursor in
/// between.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct PairState {
    closers: Vec<Pos>,
    left: Option<Selections>,
}

impl PairState {
    /// Forgets every tracked closer.
    pub(crate) fn clear(&mut self) {
        self.closers.clear();
        self.left = None;
    }

    /// Forgets every tracked closer unless `sel` is exactly where the
    /// previous pair-aware key left it.
    fn sync(&mut self, sel: &Selections) {
        if self.left.as_ref() != Some(sel) {
            self.closers.clear();
        }
    }

    fn settle(&mut self, sel: &Selections) {
        self.left = Some(sel.clone());
    }
}

/// The pair `c` opens, if any, among the kinds `ctx` has auto-closing on
/// for — or, when `surround` is set, among every kind (auto-surround has
/// its own flag, independent of auto-closing).
fn pair_opened_by(c: char, ctx: &HostContext, surround: bool) -> Option<(char, char, bool)> {
    if let Some(&(o, cl)) = BRACKETS.iter().find(|(o, _)| *o == c) {
        if surround || ctx.auto_closing_brackets {
            return Some((o, cl, false));
        }
    }
    if let Some(&(o, cl)) = QUOTES.iter().find(|(o, _)| *o == c) {
        if surround || ctx.auto_closing_quotes {
            return Some((o, cl, true));
        }
    }
    None
}

fn is_closer(c: char) -> bool {
    BRACKETS.iter().chain(QUOTES).any(|(_, cl)| *cl == c)
}

/// Whether an opener typed at `pos` auto-closes: the next character is
/// whitespace, the line's end or an `autoClosingBefore` character, and for
/// a quote the previous character is not a word character.
fn auto_closes_at<B: TextBuffer>(buf: &B, ctx: &HostContext, pos: Pos, quote: bool) -> bool {
    let after_ok = match buf.char_at(pos) {
        None => true,
        Some(next) => next.is_whitespace() || AUTO_CLOSE_BEFORE.contains(next),
    };
    if !after_ok {
        return false;
    }
    if quote && pos.col > 0 {
        if let Some(prev) = buf.char_at(Pos::new(pos.line, pos.col - 1)) {
            return ctx.char_class(prev) != CharClass::Word;
        }
    }
    true
}

/// Types `c` at every selection, applying whichever pair rule applies:
/// surround, type-over, auto-close, or else a plain insert.
pub(crate) fn type_char<B: TextBuffer>(
    buf: &mut B,
    sel: &mut Selections,
    ctx: &HostContext,
    c: char,
    state: &mut PairState,
) {
    state.sync(sel);
    let mut encoded = [0u8; 4];
    let text: &str = c.encode_utf8(&mut encoded);

    if ctx.auto_surround {
        if let Some((open, close, _)) = pair_opened_by(c, ctx, true) {
            let surroundable = sel.iter().all(|s| {
                !s.is_cursor() && !text_of(buf, s.range()).chars().all(char::is_whitespace)
            });
            if surroundable {
                surround(buf, sel, open, close);
                state.clear();
                return;
            }
        }
    }

    let all_cursors = sel.iter().all(Selection::is_cursor);
    if ctx.auto_closing_overtype
        && all_cursors
        && is_closer(c)
        && sel
            .iter()
            .all(|s| buf.char_at(s.head) == Some(c) && state.closers.contains(&s.head))
    {
        let heads: Vec<Pos> = sel.iter().map(|s| s.head).collect();
        // A closer stepped over is no longer ahead of any cursor; the rest
        // keep their place, since nothing was edited.
        state.closers.retain(|p| !heads.contains(p));
        sel.map(|s| Selection::cursor(Pos::new(s.head.line, s.head.col + 1)));
        state.settle(sel);
        return;
    }

    if all_cursors {
        if let Some((open, close, quote)) = pair_opened_by(c, ctx, false) {
            if sel.iter().all(|s| auto_closes_at(buf, ctx, s.head, quote)) {
                let pair = format!("{open}{close}");
                let edits = insert_edits(sel, &pair);
                transform_each_selection_descending(buf, sel, |_buf, s| {
                    (
                        vec![Edit::insert(s.head, pair.as_str())],
                        Selection::cursor(Pos::new(s.head.line, s.head.col + 1)),
                    )
                });
                state.closers = state
                    .closers
                    .iter()
                    .map(|p| shift_through(*p, &edits))
                    .collect();
                state.closers.extend(sel.iter().map(|s| s.head));
                state.settle(sel);
                return;
            }
        }
    }

    let edits = insert_edits(sel, text);
    insert_at_each_selection(buf, sel, text);
    state.closers = state
        .closers
        .iter()
        .map(|p| shift_through(*p, &edits))
        .collect();
    state.settle(sel);
}

/// `Backspace` between an opener and the closer [`type_char`] inserted for
/// it, at every cursor: deletes both and returns `true`. Returns `false`,
/// touching nothing, when any cursor isn't in that position (or
/// `editor.autoClosingDelete` is off), so the caller runs a plain
/// `Backspace`.
pub(crate) fn delete_pair<B: TextBuffer>(
    buf: &mut B,
    sel: &mut Selections,
    ctx: &HostContext,
    state: &mut PairState,
) -> bool {
    state.sync(sel);
    if !ctx.auto_closing_delete || state.closers.is_empty() {
        return false;
    }
    let between_pair = |s: &Selection| {
        if !s.is_cursor() || s.head.col == 0 || !state.closers.contains(&s.head) {
            return false;
        }
        let before = buf.char_at(Pos::new(s.head.line, s.head.col - 1));
        let after = buf.char_at(s.head);
        BRACKETS
            .iter()
            .chain(QUOTES)
            .any(|&(o, cl)| before == Some(o) && after == Some(cl))
    };
    if !sel.iter().all(between_pair) {
        return false;
    }
    let mut edits: Vec<Edit> = sel
        .iter()
        .map(|s| {
            Edit::delete(Range::new(
                Pos::new(s.head.line, s.head.col - 1),
                Pos::new(s.head.line, s.head.col + 1),
            ))
        })
        .collect();
    edits.sort_by_key(|e| match e {
        Edit::Delete { range } => std::cmp::Reverse(range.start),
        _ => std::cmp::Reverse(Pos::default()),
    });
    let heads: Vec<Pos> = sel.iter().map(|s| s.head).collect();
    transform_each_selection_descending(buf, sel, |_buf, s| {
        let start = Pos::new(s.head.line, s.head.col - 1);
        (
            vec![Edit::delete(Range::new(
                start,
                Pos::new(s.head.line, s.head.col + 1),
            ))],
            Selection::cursor(start),
        )
    });
    state.closers = state
        .closers
        .iter()
        .filter(|p| !heads.contains(p))
        .map(|p| shift_through(*p, &edits))
        .collect();
    state.settle(sel);
    true
}

/// Records that a plain `Backspace` (one [`delete_pair`] declined) just
/// ran, keeping the tracked closers in step with the text it removed.
/// `ranges` are the ranges it deleted, as computed before the delete.
pub(crate) fn after_backspace(state: &mut PairState, ranges: &[Range], sel: &Selections) {
    let mut sorted = ranges.to_vec();
    sorted.sort_by_key(|r| std::cmp::Reverse(r.start));
    let edits: Vec<Edit> = sorted.into_iter().map(Edit::delete).collect();
    state.closers = state
        .closers
        .iter()
        .map(|p| shift_through(*p, &edits))
        .collect();
    state.settle(sel);
}

/// The insert edits typing `text` at every selection makes, in descending
/// position order (so [`shift_through`] over them lands a position where
/// the real edit leaves it). A non-empty selection deletes its own span
/// first.
fn insert_edits(sel: &Selections, text: &str) -> Vec<Edit> {
    let mut ranges: Vec<Range> = sel.iter().map(|s| s.range()).collect();
    ranges.sort_by_key(|r| std::cmp::Reverse(r.start));
    let mut edits = Vec::new();
    for range in ranges {
        if range.start != range.end {
            edits.push(Edit::delete(range));
        }
        edits.push(Edit::insert(range.start, text));
    }
    edits
}

fn text_of<B: TextBuffer>(buf: &B, range: Range) -> String {
    let mut out = String::new();
    for line in range.start.line..=range.end.line {
        let text = buf.line(line).unwrap_or_default();
        let from = if line == range.start.line {
            range.start.col
        } else {
            0
        };
        let to = if line == range.end.line {
            range.end.col
        } else {
            usize::MAX
        };
        if line > range.start.line {
            out.push('\n');
        }
        out.extend(text.chars().skip(from).take(to.saturating_sub(from)));
    }
    out
}

/// Wraps every (non-empty) selection in `open`/`close`, keeping each one
/// selecting the same text it did, now inside the pair, with its
/// direction unchanged.
fn surround<B: TextBuffer>(buf: &mut B, sel: &mut Selections, open: char, close: char) {
    transform_each_selection_descending(buf, sel, |_buf, s| {
        let Range { start, end } = s.range();
        let edits = vec![
            Edit::insert(end, close.to_string()),
            Edit::insert(start, open.to_string()),
        ];
        let new_start = Pos::new(start.line, start.col + 1);
        let new_end = if end.line == start.line {
            Pos::new(end.line, end.col + 1)
        } else {
            end
        };
        let result = if s.head < s.anchor {
            Selection::new(new_end, new_start)
        } else {
            Selection::new(new_start, new_end)
        };
        (edits, result)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use quadraui_text::VecBuffer;

    fn cursor_at(col: usize) -> Selections {
        Selections::single(Selection::cursor(Pos::new(0, col)))
    }

    fn type_all(
        buf: &mut VecBuffer,
        sel: &mut Selections,
        ctx: &HostContext,
        s: &str,
    ) -> PairState {
        let mut state = PairState::default();
        for c in s.chars() {
            type_char(buf, sel, ctx, c, &mut state);
        }
        state
    }

    #[test]
    fn an_opener_at_the_end_of_a_line_inserts_its_closer() {
        let mut buf = VecBuffer::from_text("f");
        let mut sel = cursor_at(1);
        type_all(&mut buf, &mut sel, &HostContext::default(), "(");
        assert_eq!(buf.text(), "f()");
        assert_eq!(sel.primary().head, Pos::new(0, 2));
    }

    #[test]
    fn an_opener_before_a_word_character_does_not_auto_close() {
        let mut buf = VecBuffer::from_text("x");
        let mut sel = cursor_at(0);
        type_all(&mut buf, &mut sel, &HostContext::default(), "(");
        assert_eq!(buf.text(), "(x");
    }

    #[test]
    fn a_quote_after_a_word_character_does_not_auto_close() {
        let mut buf = VecBuffer::from_text("don");
        let mut sel = cursor_at(3);
        type_all(&mut buf, &mut sel, &HostContext::default(), "'");
        assert_eq!(buf.text(), "don'");
    }

    #[test]
    fn typing_the_closer_steps_over_the_auto_inserted_one() {
        let mut buf = VecBuffer::from_text("");
        let mut sel = cursor_at(0);
        type_all(&mut buf, &mut sel, &HostContext::default(), "(ab)");
        assert_eq!(buf.text(), "(ab)");
        assert_eq!(sel.primary().head, Pos::new(0, 4));
    }

    #[test]
    fn a_hand_typed_closer_is_never_stepped_over() {
        let mut buf = VecBuffer::from_text(")");
        let mut sel = cursor_at(0);
        type_all(&mut buf, &mut sel, &HostContext::default(), ")");
        assert_eq!(buf.text(), "))");
    }

    #[test]
    fn backspace_between_an_auto_inserted_pair_deletes_both() {
        let mut buf = VecBuffer::from_text("");
        let mut sel = cursor_at(0);
        let ctx = HostContext::default();
        let mut state = type_all(&mut buf, &mut sel, &ctx, "[");
        assert!(delete_pair(&mut buf, &mut sel, &ctx, &mut state));
        assert_eq!(buf.text(), "");
        assert_eq!(sel.primary().head, Pos::new(0, 0));
    }

    #[test]
    fn backspace_after_the_host_moved_the_cursor_keeps_the_closer() {
        let mut buf = VecBuffer::from_text("");
        let mut sel = cursor_at(0);
        let ctx = HostContext::default();
        let mut state = type_all(&mut buf, &mut sel, &ctx, "(");
        // The host moves the cursor away and back.
        sel = cursor_at(1);
        state.left = Some(cursor_at(0));
        assert!(!delete_pair(&mut buf, &mut sel, &ctx, &mut state));
    }

    #[test]
    fn an_opener_over_a_selection_surrounds_it() {
        let mut buf = VecBuffer::from_text("a bc d");
        let mut sel = Selections::single(Selection::new(Pos::new(0, 2), Pos::new(0, 4)));
        type_all(&mut buf, &mut sel, &HostContext::default(), "\"");
        assert_eq!(buf.text(), "a \"bc\" d");
        assert_eq!(
            *sel.primary(),
            Selection::new(Pos::new(0, 3), Pos::new(0, 5))
        );
    }

    #[test]
    fn every_pair_rule_can_be_switched_off() {
        let ctx = HostContext {
            auto_closing_brackets: false,
            auto_closing_quotes: false,
            auto_surround: false,
            ..HostContext::default()
        };
        let mut buf = VecBuffer::from_text("");
        let mut sel = cursor_at(0);
        type_all(&mut buf, &mut sel, &ctx, "(\"");
        assert_eq!(buf.text(), "(\"");

        let mut buf = VecBuffer::from_text("ab");
        let mut sel = Selections::single(Selection::new(Pos::new(0, 0), Pos::new(0, 2)));
        type_all(&mut buf, &mut sel, &ctx, "(");
        assert_eq!(buf.text(), "(");
    }

    #[test]
    fn overtype_and_delete_can_be_switched_off() {
        let ctx = HostContext {
            auto_closing_overtype: false,
            auto_closing_delete: false,
            ..HostContext::default()
        };
        let mut buf = VecBuffer::from_text("");
        let mut sel = cursor_at(0);
        let mut state = type_all(&mut buf, &mut sel, &ctx, "()");
        assert_eq!(buf.text(), "())");
        assert!(!delete_pair(&mut buf, &mut sel, &ctx, &mut state));
    }

    #[test]
    fn every_cursor_auto_closes_independently() {
        let mut buf = VecBuffer::from_text("a\nb");
        let mut sel = Selections::single(Selection::cursor(Pos::new(0, 1)));
        sel.push(Selection::cursor(Pos::new(1, 1)));
        type_all(&mut buf, &mut sel, &HostContext::default(), "{x}");
        assert_eq!(buf.text(), "a{x}\nb{x}");
    }
}
