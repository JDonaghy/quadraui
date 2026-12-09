//! [`EditEngine`]: the VS Code-style keymap's own pieces on top of
//! `quadraui-text`'s buffer/selection/key/effect seam — the
//! [`HostContext`] options its grammar reads, and the engine itself.
//!
//! The grammar implemented here is deliberately small — char/word/line/
//! document motions (arrows, `Ctrl+Left`/`Right` word, `Home`/`End` with
//! smart-Home, `Ctrl+Home`/`End`, `PageUp`/`PageDown`), `Shift+...`
//! selection extension of each of those motions, and the two whole-span
//! selection commands (`Ctrl+L` select line, `Ctrl+A` select all) — enough
//! to prove the key → selection loop end to end plus its extension story.
//! Editing, clipboard and undo effects are later work on top of this same
//! loop.

use quadraui_text::{Effect, Key, Modifiers, NamedKey, Pos, Selection, Selections, TextBuffer};

/// Host options this keymap's grammar reads, named after the VS Code
/// setting they mirror.
///
/// Not every option here is consulted by this crate's current minimal
/// grammar's test surface, but each is already load-bearing for the
/// motions it names — `word_separators` for `Ctrl+Left`/`Right`,
/// `viewport_rows` for `PageUp`/`PageDown`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct HostContext {
    /// `editor.wordSeparators` — characters that end a word run on their
    /// own (each its own word) rather than extending it, for `Ctrl+Left`/
    /// `Ctrl+Right` word motions. Anything not in this set and not
    /// whitespace is a word character.
    pub word_separators: String,
    /// Visible rows in the host's viewport, for `PageUp`/`PageDown`.
    pub viewport_rows: usize,
}

impl Default for HostContext {
    /// VS Code's own default `editor.wordSeparators` value, and a
    /// reasonable terminal/editor viewport height.
    fn default() -> Self {
        Self {
            word_separators: "`~!@#$%^&*()-=+[{]}\\|;:'\",.<>/?".to_string(),
            viewport_rows: 24,
        }
    }
}

/// A position's character class for word motions: whitespace, a "word"
/// character (anything not whitespace and not a configured word
/// separator), or a separator (its own single-character class, so a run
/// of punctuation stops at each character the way VS Code's own word
/// motion does).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Blank,
    Word,
    Separator,
}

impl HostContext {
    fn char_class(&self, c: char) -> CharClass {
        if c.is_whitespace() {
            CharClass::Blank
        } else if self.word_separators.contains(c) {
            CharClass::Separator
        } else {
            CharClass::Word
        }
    }
}

/// The edit engine: no fields yet — this first slice is motions only, which
/// need no state beyond the host's own [`Selections`]. A later slice
/// (pending multi-key chords, a sticky goal column, …) grows this struct;
/// callers must not assume it stays empty.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EditEngine {
    _private: (),
}

impl EditEngine {
    /// A fresh engine. Holds no buffer or selections of its own — every
    /// call takes the host's [`TextBuffer`] and [`Selections`] by
    /// reference, so one engine can drive any buffer/selection pair.
    pub fn new() -> Self {
        Self::default()
    }

    /// Handles one key (plus the modifiers held alongside it), moving
    /// every selection in `sel` in place and returning the [`Effect`]s the
    /// host should carry out, in order.
    ///
    /// Every motion below moves `head`; with `Shift` held it extends the
    /// selection (`anchor` stays put), otherwise it collapses to a cursor
    /// at the new position — the VS Code convention this keymap mirrors.
    /// Plain `Left`/`Right` (no `Ctrl`) are the one exception: on a
    /// non-empty selection they collapse to the selection's start/end
    /// without moving, rather than moving `head` first — also VS Code's
    /// convention. `Ctrl+L` and `Ctrl+A` set a whole-span selection
    /// directly rather than moving `head` from where it was, so
    /// `mods.shift` plays no part in those two.
    pub fn handle_key<B: TextBuffer>(
        &mut self,
        key: Key,
        mods: Modifiers,
        buf: &mut B,
        sel: &mut Selections,
        ctx: &HostContext,
    ) -> Vec<Effect> {
        let buf: &B = buf;
        let shift = mods.shift;
        match key {
            Key::Named(NamedKey::Left) if mods.ctrl => {
                move_or_extend(sel, shift, |pos| word_backward(buf, ctx, pos))
            }
            Key::Named(NamedKey::Right) if mods.ctrl => {
                move_or_extend(sel, shift, |pos| word_forward(buf, ctx, pos))
            }
            Key::Named(NamedKey::Home) if mods.ctrl => move_or_extend(sel, shift, |_| doc_start()),
            Key::Named(NamedKey::End) if mods.ctrl => move_or_extend(sel, shift, |_| doc_end(buf)),
            Key::Named(NamedKey::Left) => {
                move_or_collapse(sel, shift, Edge::Start, |pos| move_char_left(buf, pos))
            }
            Key::Named(NamedKey::Right) => {
                move_or_collapse(sel, shift, Edge::End, |pos| move_char_right(buf, pos))
            }
            Key::Named(NamedKey::Up) => move_or_extend(sel, shift, |pos| move_line_up(buf, pos)),
            Key::Named(NamedKey::Down) => {
                move_or_extend(sel, shift, |pos| move_line_down(buf, pos))
            }
            Key::Named(NamedKey::Home) => move_or_extend(sel, shift, |pos| smart_home(buf, pos)),
            Key::Named(NamedKey::End) => move_or_extend(sel, shift, |pos| line_end(buf, pos)),
            Key::Named(NamedKey::PageUp) => {
                move_or_extend(sel, shift, |pos| page_up(buf, ctx, pos))
            }
            Key::Named(NamedKey::PageDown) => {
                move_or_extend(sel, shift, |pos| page_down(buf, ctx, pos))
            }
            Key::Char('l') | Key::Char('L') if mods.ctrl && !mods.shift && !mods.alt => {
                sel.map(|s| select_line(buf, s));
            }
            Key::Char('a') | Key::Char('A') if mods.ctrl && !mods.shift && !mods.alt => {
                *sel = Selections::single(Selection::new(doc_start(), doc_end(buf)));
            }
            _ => {}
        }
        Vec::new()
    }
}

/// Moves every selection in `sel` by applying `motion` to its `head`. With
/// `shift` extends the selection, keeping `anchor` where it was; without it
/// collapses to a cursor at the new `head`, discarding any prior `anchor`.
fn move_or_extend(sel: &mut Selections, shift: bool, motion: impl Fn(Pos) -> Pos) {
    sel.map(|s| {
        let head = motion(s.head);
        if shift {
            Selection::new(s.anchor, head)
        } else {
            Selection::cursor(head)
        }
    });
}

/// Which end of a non-empty selection a plain, unmodified horizontal arrow
/// collapses to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Edge {
    Start,
    End,
}

/// `Left`/`Right` with no `Ctrl` held: with `Shift` held, extends the
/// selection by applying `motion` to `head`, same as [`move_or_extend`]. Held
/// alone on a non-empty selection, collapses to that selection's `edge`
/// (start for `Left`, end for `Right`) without moving — the transition an
/// arrow key without `Shift` makes in VS Code, which dismisses the selection
/// onto the near edge the key points at rather than stepping past it. On an
/// already-collapsed cursor, falls back to applying `motion` to `head` like
/// any other unmodified motion.
fn move_or_collapse(sel: &mut Selections, shift: bool, edge: Edge, motion: impl Fn(Pos) -> Pos) {
    sel.map(|s| {
        if shift {
            let head = motion(s.head);
            Selection::new(s.anchor, head)
        } else if s.is_cursor() {
            Selection::cursor(motion(s.head))
        } else {
            let range = s.range();
            Selection::cursor(match edge {
                Edge::Start => range.start,
                Edge::End => range.end,
            })
        }
    });
}

/// `Ctrl+L` — "Select Line": grows `sel` to cover every full line it
/// currently touches (`anchor` at the first touched line's start, `head`
/// one line past the last touched line's start). Pressed again on a
/// selection that already starts and touches full lines this way, it grows
/// by one further line, so repeated presses walk down the buffer one line
/// at a time. On the buffer's last line (no further line to extend into),
/// it instead lands `head` on that line's own end, so repeats there are a
/// no-op rather than reaching past the buffer.
fn select_line<B: TextBuffer>(buf: &B, sel: Selection) -> Selection {
    let range = sel.range();
    let first_line = range.start.line;
    let touched_through = range.end.line + 1;
    let line_count = buf.line_count();
    let head = if touched_through < line_count {
        Pos::new(touched_through, 0)
    } else {
        let last = line_count.saturating_sub(1);
        Pos::new(last, buf.line_len(last))
    };
    Selection::new(Pos::new(first_line, 0), head)
}

/// `Left` — one character left, wrapping to the end of the previous line
/// at column 0 (no-op at the very start of the buffer).
fn move_char_left<B: TextBuffer>(buf: &B, pos: Pos) -> Pos {
    step_backward(buf, pos).unwrap_or(pos)
}

/// `Right` — one character right, wrapping to the start of the next line
/// at the end of a line (no-op at the very end of the buffer).
fn move_char_right<B: TextBuffer>(buf: &B, pos: Pos) -> Pos {
    step_forward(buf, pos).unwrap_or(pos)
}

/// `Up` — one line up, clamping the column to the destination line's
/// length (no sticky goal column yet). No-op on the first line.
fn move_line_up<B: TextBuffer>(buf: &B, pos: Pos) -> Pos {
    match pos.line.checked_sub(1) {
        Some(line) => Pos::new(line, pos.col.min(buf.line_len(line))),
        None => pos,
    }
}

/// `Down` — one line down, clamping the column to the destination line's
/// length. No-op on the last line.
fn move_line_down<B: TextBuffer>(buf: &B, pos: Pos) -> Pos {
    let next = pos.line + 1;
    if next < buf.line_count() {
        Pos::new(next, pos.col.min(buf.line_len(next)))
    } else {
        pos
    }
}

/// `End` — the end of the current line (one past its last character, the
/// landing column every other motion here also uses — this crate has no
/// Normal-mode-style "never past the last character" clamp).
fn line_end<B: TextBuffer>(buf: &B, pos: Pos) -> Pos {
    Pos::new(pos.line, buf.line_len(pos.line))
}

/// `Home` — VS Code's smart-Home: the line's first non-blank column, or
/// column 0 if the cursor is already there (or the line is all blank).
fn smart_home<B: TextBuffer>(buf: &B, pos: Pos) -> Pos {
    let line = buf.line(pos.line).unwrap_or_default();
    let first_non_blank = line.chars().take_while(char::is_ascii_whitespace).count();
    let col = if pos.col == first_non_blank {
        0
    } else {
        first_non_blank
    };
    Pos::new(pos.line, col)
}

/// `Ctrl+Home` — the very start of the buffer.
fn doc_start() -> Pos {
    Pos::new(0, 0)
}

/// `Ctrl+End` — the very end of the buffer (the end of its last line).
fn doc_end<B: TextBuffer>(buf: &B) -> Pos {
    let last = buf.line_count().saturating_sub(1);
    Pos::new(last, buf.line_len(last))
}

/// `PageUp` — `ctx.viewport_rows` lines up, clamping the column to the
/// destination line's length.
fn page_up<B: TextBuffer>(buf: &B, ctx: &HostContext, pos: Pos) -> Pos {
    let line = pos.line.saturating_sub(ctx.viewport_rows);
    Pos::new(line, pos.col.min(buf.line_len(line)))
}

/// `PageDown` — `ctx.viewport_rows` lines down, clamped to the last line
/// and with the column clamped to its length.
fn page_down<B: TextBuffer>(buf: &B, ctx: &HostContext, pos: Pos) -> Pos {
    let max_line = buf.line_count().saturating_sub(1);
    let line = (pos.line + ctx.viewport_rows).min(max_line);
    Pos::new(line, pos.col.min(buf.line_len(line)))
}

/// Steps `pos` one character forward, crossing into the next line at the
/// end of the current one. `None` at the very end of the buffer.
fn step_forward<B: TextBuffer>(buf: &B, pos: Pos) -> Option<Pos> {
    let line_len = buf.line_len(pos.line);
    if pos.col < line_len {
        Some(Pos::new(pos.line, pos.col + 1))
    } else if pos.line + 1 < buf.line_count() {
        Some(Pos::new(pos.line + 1, 0))
    } else {
        None
    }
}

/// Steps `pos` one character backward, crossing into the end of the
/// previous line at column 0. `None` at the very start of the buffer.
fn step_backward<B: TextBuffer>(buf: &B, pos: Pos) -> Option<Pos> {
    if pos.col > 0 {
        Some(Pos::new(pos.line, pos.col - 1))
    } else if pos.line > 0 {
        let prev = pos.line - 1;
        Some(Pos::new(prev, buf.line_len(prev)))
    } else {
        None
    }
}

/// The character class at `pos`, treating a position one past a line's
/// last character as [`CharClass::Blank`] (a virtual newline) as long as
/// there's a further line — i.e. `None` only at the very end of the
/// buffer, where there is no "next character" at all.
fn class_at<B: TextBuffer>(buf: &B, ctx: &HostContext, pos: Pos) -> Option<CharClass> {
    if let Some(c) = buf.char_at(pos) {
        Some(ctx.char_class(c))
    } else if pos.line + 1 < buf.line_count() {
        Some(CharClass::Blank)
    } else {
        None
    }
}

/// `Ctrl+Right` — the start of the next word: skips the rest of the
/// current word/separator run (if the cursor sits inside one), then skips
/// any blanks, landing on the first non-blank character after them (or at
/// the end of the buffer, if the current run reaches it first).
fn word_forward<B: TextBuffer>(buf: &B, ctx: &HostContext, pos: Pos) -> Pos {
    let mut cur = pos;
    let Some(class) = class_at(buf, ctx, cur) else {
        return cur;
    };
    if class != CharClass::Blank {
        loop {
            let Some(next) = step_forward(buf, cur) else {
                return cur;
            };
            if class_at(buf, ctx, next) == Some(class) {
                cur = next;
            } else {
                cur = next;
                break;
            }
        }
    }
    while class_at(buf, ctx, cur) == Some(CharClass::Blank) {
        match step_forward(buf, cur) {
            Some(next) => cur = next,
            None => break,
        }
    }
    cur
}

/// `Ctrl+Left` — the start of the previous (or current, if the cursor
/// isn't already at its start) word: skips any blanks backward, then skips
/// the rest of the word/separator run backward, landing on its first
/// character.
fn word_backward<B: TextBuffer>(buf: &B, ctx: &HostContext, pos: Pos) -> Pos {
    let Some(mut cur) = step_backward(buf, pos) else {
        return pos;
    };
    while matches!(class_at(buf, ctx, cur), Some(CharClass::Blank) | None) {
        match step_backward(buf, cur) {
            Some(prev) => cur = prev,
            None => return cur,
        }
    }
    let Some(class) = class_at(buf, ctx, cur) else {
        return cur;
    };
    while let Some(prev) = step_backward(buf, cur) {
        if class_at(buf, ctx, prev) == Some(class) {
            cur = prev;
        } else {
            break;
        }
    }
    cur
}

#[cfg(test)]
mod tests {
    use super::*;
    use quadraui_text::VecBuffer;

    fn ctrl() -> Modifiers {
        Modifiers {
            ctrl: true,
            ..Modifiers::default()
        }
    }

    fn shift() -> Modifiers {
        Modifiers {
            shift: true,
            ..Modifiers::default()
        }
    }

    fn head_after<B: TextBuffer>(
        engine: &mut EditEngine,
        key: Key,
        mods: Modifiers,
        buf: &mut B,
        sel: &mut Selections,
        ctx: &HostContext,
    ) -> Pos {
        engine.handle_key(key, mods, buf, sel, ctx);
        sel.primary().head
    }

    #[test]
    fn right_moves_one_char_and_wraps_to_next_line() {
        let mut buf = VecBuffer::from_text("ab\ncd");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();

        assert_eq!(
            head_after(
                &mut engine,
                Key::Named(NamedKey::Right),
                Modifiers::default(),
                &mut buf,
                &mut sel,
                &ctx
            ),
            Pos::new(0, 1)
        );
        head_after(
            &mut engine,
            Key::Named(NamedKey::Right),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 2));
        assert_eq!(
            head_after(
                &mut engine,
                Key::Named(NamedKey::Right),
                Modifiers::default(),
                &mut buf,
                &mut sel,
                &ctx
            ),
            Pos::new(1, 0)
        );
    }

    #[test]
    fn right_is_a_no_op_at_the_end_of_the_buffer() {
        let mut buf = VecBuffer::from_text("a");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));

        head_after(
            &mut engine,
            Key::Named(NamedKey::Right),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 1));
    }

    #[test]
    fn left_moves_one_char_and_wraps_to_previous_line() {
        let mut buf = VecBuffer::from_text("ab\ncd");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(1, 0));

        head_after(
            &mut engine,
            Key::Named(NamedKey::Left),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 2));
    }

    #[test]
    fn left_is_a_no_op_at_the_start_of_the_buffer() {
        let mut buf = VecBuffer::from_text("ab");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();

        head_after(
            &mut engine,
            Key::Named(NamedKey::Left),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 0));
    }

    #[test]
    fn up_and_down_clamp_the_column_to_the_destination_line() {
        let mut buf = VecBuffer::from_text("abcdef\nhi");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 5));

        head_after(
            &mut engine,
            Key::Named(NamedKey::Down),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(1, 2));

        head_after(
            &mut engine,
            Key::Named(NamedKey::Up),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 2));
    }

    #[test]
    fn up_and_down_are_no_ops_at_the_buffer_edges() {
        let mut buf = VecBuffer::from_text("a\nb");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();

        head_after(
            &mut engine,
            Key::Named(NamedKey::Up),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 0));

        sel = Selections::cursor(Pos::new(1, 1));
        head_after(
            &mut engine,
            Key::Named(NamedKey::Down),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(1, 1));
    }

    #[test]
    fn home_toggles_between_first_non_blank_and_column_zero() {
        let mut buf = VecBuffer::from_text("  abc");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 4));

        head_after(
            &mut engine,
            Key::Named(NamedKey::Home),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 2));

        head_after(
            &mut engine,
            Key::Named(NamedKey::Home),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 0));

        head_after(
            &mut engine,
            Key::Named(NamedKey::Home),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 2));
    }

    #[test]
    fn home_on_an_all_blank_line_toggles_end_and_column_zero() {
        // An all-blank line has no non-blank column to stop at, so the
        // first-non-blank landing is the line's own length (its end) — the
        // same toggle as any other line, just with "first non-blank" and
        // "end of line" coinciding.
        let mut buf = VecBuffer::from_text("   ");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));

        head_after(
            &mut engine,
            Key::Named(NamedKey::Home),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 3));

        head_after(
            &mut engine,
            Key::Named(NamedKey::Home),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 0));
    }

    #[test]
    fn end_goes_to_one_past_the_last_character() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();

        head_after(
            &mut engine,
            Key::Named(NamedKey::End),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 3));
    }

    #[test]
    fn ctrl_home_and_end_go_to_the_buffer_edges() {
        let mut buf = VecBuffer::from_text("abc\ndefgh");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));

        head_after(
            &mut engine,
            Key::Named(NamedKey::End),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(1, 5));

        head_after(
            &mut engine,
            Key::Named(NamedKey::Home),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 0));
    }

    #[test]
    fn page_up_and_down_move_by_viewport_rows_clamped_to_the_buffer() {
        let text = (0..50)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let mut buf = VecBuffer::from_text(&text);
        let ctx = HostContext {
            viewport_rows: 10,
            ..HostContext::default()
        };
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();

        head_after(
            &mut engine,
            Key::Named(NamedKey::PageDown),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head.line, 10);

        sel = Selections::cursor(Pos::new(5, 0));
        head_after(
            &mut engine,
            Key::Named(NamedKey::PageUp),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head.line, 0);

        sel = Selections::cursor(Pos::new(45, 0));
        head_after(
            &mut engine,
            Key::Named(NamedKey::PageDown),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head.line, 49);
    }

    #[test]
    fn ctrl_right_moves_word_by_word() {
        let mut buf = VecBuffer::from_text("foo bar.baz");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();

        head_after(
            &mut engine,
            Key::Named(NamedKey::Right),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 4), "lands at 'bar'");

        head_after(
            &mut engine,
            Key::Named(NamedKey::Right),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(
            sel.primary().head,
            Pos::new(0, 7),
            "stops at the '.' separator"
        );

        head_after(
            &mut engine,
            Key::Named(NamedKey::Right),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 8), "lands at 'baz'");

        head_after(
            &mut engine,
            Key::Named(NamedKey::Right),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 11), "end of buffer");
    }

    #[test]
    fn ctrl_left_moves_word_by_word() {
        let mut buf = VecBuffer::from_text("foo bar.baz");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 11));

        head_after(
            &mut engine,
            Key::Named(NamedKey::Left),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 8), "lands at 'baz'");

        head_after(
            &mut engine,
            Key::Named(NamedKey::Left),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(
            sel.primary().head,
            Pos::new(0, 7),
            "stops at the '.' separator"
        );

        head_after(
            &mut engine,
            Key::Named(NamedKey::Left),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 4), "lands at 'bar'");

        head_after(
            &mut engine,
            Key::Named(NamedKey::Left),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 0), "lands at 'foo'");

        head_after(
            &mut engine,
            Key::Named(NamedKey::Left),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(
            sel.primary().head,
            Pos::new(0, 0),
            "no-op at start of buffer"
        );
    }

    #[test]
    fn word_motions_cross_blank_lines() {
        // A blank line (or a run of several) is treated as part of the
        // separator run between words, not a word of its own — one
        // `Ctrl+Right` from the start of "foo" lands straight on "bar",
        // skipping the blank line entirely.
        let mut buf = VecBuffer::from_text("foo\n\nbar");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();

        head_after(
            &mut engine,
            Key::Named(NamedKey::Right),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(2, 0));

        head_after(
            &mut engine,
            Key::Named(NamedKey::Left),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 0));
    }

    #[test]
    fn every_selection_moves_independently() {
        let mut buf = VecBuffer::from_text("abcdef");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));
        sel.push(Selection::cursor(Pos::new(0, 4)));

        engine.handle_key(
            Key::Named(NamedKey::Right),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        let heads: Vec<Pos> = sel.iter().map(|s| s.head).collect();
        assert_eq!(heads, vec![Pos::new(0, 2), Pos::new(0, 5)]);
    }

    #[test]
    fn an_unhandled_key_leaves_selections_untouched() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));

        let effects = engine.handle_key(
            Key::Char('x'),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert!(effects.is_empty());
        assert_eq!(sel.primary().head, Pos::new(0, 1));
    }

    #[test]
    fn shift_right_extends_the_selection_keeping_the_anchor() {
        let mut buf = VecBuffer::from_text("abcdef");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));

        engine.handle_key(
            Key::Named(NamedKey::Right),
            shift(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().anchor, Pos::new(0, 1));
        assert_eq!(sel.primary().head, Pos::new(0, 2));

        engine.handle_key(
            Key::Named(NamedKey::Right),
            shift(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().anchor, Pos::new(0, 1));
        assert_eq!(sel.primary().head, Pos::new(0, 3));
    }

    #[test]
    fn shift_left_extends_backwards_reversing_the_selection() {
        let mut buf = VecBuffer::from_text("abcdef");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 3));

        engine.handle_key(
            Key::Named(NamedKey::Left),
            shift(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().anchor, Pos::new(0, 3));
        assert_eq!(sel.primary().head, Pos::new(0, 2));
        assert!(sel.primary().is_reversed());
    }

    #[test]
    fn a_plain_motion_after_extending_collapses_to_the_new_head() {
        let mut buf = VecBuffer::from_text("abcdef");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));

        engine.handle_key(
            Key::Named(NamedKey::Right),
            shift(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        engine.handle_key(
            Key::Named(NamedKey::Right),
            shift(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(
            sel.primary(),
            &Selection::new(Pos::new(0, 1), Pos::new(0, 3))
        );

        // The next motion without Shift collapses to a cursor at the
        // selection's end without moving further — the same "dismiss the
        // selection onto the edge the key points at" transition an arrow
        // key without Shift makes in VS Code.
        engine.handle_key(
            Key::Named(NamedKey::Right),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary(), &Selection::cursor(Pos::new(0, 3)));
    }

    #[test]
    fn a_plain_left_after_extending_collapses_to_the_selection_start() {
        let mut buf = VecBuffer::from_text("abcdef");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 3));

        engine.handle_key(
            Key::Named(NamedKey::Left),
            shift(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        engine.handle_key(
            Key::Named(NamedKey::Left),
            shift(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(
            sel.primary(),
            &Selection::new(Pos::new(0, 3), Pos::new(0, 1))
        );
        assert!(sel.primary().is_reversed());

        // The next motion without Shift collapses to a cursor at the
        // (reversed) selection's start without moving further.
        engine.handle_key(
            Key::Named(NamedKey::Left),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary(), &Selection::cursor(Pos::new(0, 1)));
    }

    #[test]
    fn shift_ctrl_right_extends_by_word() {
        let mut buf = VecBuffer::from_text("foo bar");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();

        let mods = Modifiers {
            shift: true,
            ctrl: true,
            ..Modifiers::default()
        };
        engine.handle_key(Key::Named(NamedKey::Right), mods, &mut buf, &mut sel, &ctx);
        assert_eq!(
            sel.primary(),
            &Selection::new(Pos::new(0, 0), Pos::new(0, 4))
        );
    }

    #[test]
    fn shift_extends_every_selection_independently() {
        let mut buf = VecBuffer::from_text("abcdef");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));
        sel.push(Selection::cursor(Pos::new(0, 4)));

        engine.handle_key(
            Key::Named(NamedKey::Right),
            shift(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        let selections: Vec<Selection> = sel.iter().copied().collect();
        assert_eq!(
            selections,
            vec![
                Selection::new(Pos::new(0, 1), Pos::new(0, 2)),
                Selection::new(Pos::new(0, 4), Pos::new(0, 5)),
            ]
        );
    }

    #[test]
    fn ctrl_l_selects_the_current_line_and_grows_on_repeat() {
        let mut buf = VecBuffer::from_text("foo\nbar\nbaz");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));

        engine.handle_key(Key::Char('l'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(
            sel.primary(),
            &Selection::new(Pos::new(0, 0), Pos::new(1, 0))
        );

        // Pressed again on an already whole-line selection, grows by one
        // more line rather than shrinking back to the first.
        engine.handle_key(Key::Char('l'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(
            sel.primary(),
            &Selection::new(Pos::new(0, 0), Pos::new(2, 0))
        );
    }

    #[test]
    fn ctrl_l_on_the_last_line_selects_to_its_end_instead_of_past_the_buffer() {
        let mut buf = VecBuffer::from_text("foo\nbar");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(1, 1));

        engine.handle_key(Key::Char('L'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(
            sel.primary(),
            &Selection::new(Pos::new(1, 0), Pos::new(1, 3))
        );

        // A second press on this now-final selection is a no-op: there's
        // no further line to grow into.
        engine.handle_key(Key::Char('L'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(
            sel.primary(),
            &Selection::new(Pos::new(1, 0), Pos::new(1, 3))
        );
    }

    #[test]
    fn ctrl_l_covers_every_line_a_multi_line_selection_touches() {
        let mut buf = VecBuffer::from_text("foo\nbar\nbaz\nqux");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::single(Selection::new(Pos::new(0, 2), Pos::new(2, 1)));

        engine.handle_key(Key::Char('l'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(
            sel.primary(),
            &Selection::new(Pos::new(0, 0), Pos::new(3, 0))
        );
    }

    #[test]
    fn ctrl_a_selects_the_whole_buffer_and_drops_extra_selections() {
        let mut buf = VecBuffer::from_text("foo\nbar\nbaz");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(1, 1));
        sel.push(Selection::cursor(Pos::new(2, 0)));

        engine.handle_key(Key::Char('a'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(sel.len(), 1);
        assert_eq!(
            sel.primary(),
            &Selection::new(Pos::new(0, 0), Pos::new(2, 3))
        );
    }
}
