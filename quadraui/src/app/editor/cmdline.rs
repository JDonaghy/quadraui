//! The `:` command line and `/`/`?` search prompt [`super::EditorWidget`]
//! opens on top of its session.
//!
//! [`Prompt`] is the transient single-line buffer while one is open, with
//! vim's own command-line editing (`<Left>`/`<Right>`/`<Home>`/`<End>`
//! move the edit point, `<C-u>`/`<C-w>` kill to the start/previous word,
//! `<Up>`/`<Down>` walk the history [`super::EditorWidget`] feeds it) —
//! the actual command execution (`quadraui_editor::execute_line`) and
//! search matching (`quadraui_editor::find_match`/`line_matches`) are
//! this crate's own `quadraui-editor` dependency's job; this module only
//! adds what's specific to rendering the prompt as this widget's own
//! UI: the glyph/style choices and turning a search's byte-range matches
//! into [`EditorStyledSpan`]s for incremental highlight.

use crate::primitives::editor::{EditorStyledSpan, Style as EditorStyle};
use crate::types::Color;

/// Which surface an open prompt is — `:`'s command line, or `/`/`?`'s
/// search (the direction `n`/`N` repeat afterwards).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptKind {
    /// `:` — a line [`quadraui_editor::execute_line`] runs against the
    /// session's document on submit.
    Command,
    /// `/` — search forward from the cursor.
    SearchForward,
    /// `?` — search backward from the cursor.
    SearchBackward,
}

impl PromptKind {
    /// The character vim itself shows at the prompt's left edge.
    pub fn glyph(self) -> char {
        match self {
            PromptKind::Command => ':',
            PromptKind::SearchForward => '/',
            PromptKind::SearchBackward => '?',
        }
    }

    /// Is this one of the two search prompts, not the command line?
    pub(super) fn is_search(self) -> bool {
        !matches!(self, PromptKind::Command)
    }
}

/// An open prompt's transient state: what's been typed so far, as plain
/// `char`s rather than a `String` so [`super::EditorWidget`]'s own
/// editing never has to worry about splitting a multi-byte character off
/// the middle, plus the vim-style command-line editing state
/// ([`Self::cursor`], [`Self::history_pos`]/[`Self::draft`]) every typed
/// key below reads or writes.
#[derive(Clone, Debug)]
pub(super) struct Prompt {
    pub kind: PromptKind,
    chars: Vec<char>,
    /// 0-based index into [`Self::chars`] where the next typed character
    /// lands, and what `<Left>`/`<Right>`/`<Home>`/`<End>` move and
    /// `<C-u>`/`<C-w>` delete relative to — vim's own command-line
    /// cursor, independent of the session's main multi-line one.
    cursor: usize,
    /// Which entry of the caller-supplied history [`Self::history_up`]/
    /// [`Self::history_down`] last recalled, if any — `None` means
    /// what's typed is the user's own, not a recalled entry.
    history_pos: Option<usize>,
    /// What was typed before the first `<Up>` recalled history, restored
    /// by `<Down>` once it walks back past the newest entry — vim's own
    /// "history doesn't just throw away what you were typing" behaviour.
    draft: Option<String>,
}

impl Prompt {
    pub fn new(kind: PromptKind) -> Self {
        Self {
            kind,
            chars: Vec::new(),
            cursor: 0,
            history_pos: None,
            draft: None,
        }
    }

    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    /// 0-based `char` offset into [`Self::text`] the next typed character
    /// lands at — a host painting its own caret inside the prompt reads
    /// this; the built-in rendering (a flat `"{glyph}{text}"`, like
    /// `quadraui::examples::common::editor_widget`'s status line) has
    /// none of its own.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Inserts `c` at [`Self::cursor`], advancing it past the new
    /// character — not necessarily an append: `<Left>`/`<Right>` may have
    /// moved [`Self::cursor`] into the middle of what's already typed.
    pub fn push(&mut self, c: char) {
        self.chars.insert(self.cursor, c);
        self.cursor += 1;
        self.history_pos = None;
    }

    /// Removes the character just before [`Self::cursor`] (vim's own
    /// `<BS>`), reporting whether the line was already empty (the
    /// caller's cue to cancel the prompt instead — vim's own convention
    /// for backspacing an empty command/search line). A no-op, not a
    /// cancel, when the line has text but the cursor already sits at its
    /// start — there's nothing before it to remove.
    pub fn backspace(&mut self) -> bool {
        if self.chars.is_empty() {
            return true;
        }
        if self.cursor > 0 {
            self.chars.remove(self.cursor - 1);
            self.cursor -= 1;
            self.history_pos = None;
        }
        false
    }

    /// `<Left>`.
    pub fn move_left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    /// `<Right>`.
    pub fn move_right(&mut self) {
        self.cursor = (self.cursor + 1).min(self.chars.len());
    }

    /// `<Home>`/`<C-b>`'s own vim spelling (`:h c_CTRL-B`).
    pub fn move_home(&mut self) {
        self.cursor = 0;
    }

    /// `<End>`/`<C-e>`'s own vim spelling (`:h c_CTRL-E`).
    pub fn move_end(&mut self) {
        self.cursor = self.chars.len();
    }

    /// `<C-u>` (`:h c_CTRL-U`): deletes from the line's start up to
    /// (not including) [`Self::cursor`], landing at column 0.
    pub fn kill_to_start(&mut self) {
        self.chars.drain(0..self.cursor);
        self.cursor = 0;
        self.history_pos = None;
    }

    /// `<C-w>` (`:h c_CTRL-W`): deletes the word just before
    /// [`Self::cursor`] — any run of whitespace right before it, then the
    /// non-whitespace run before that.
    pub fn kill_word_back(&mut self) {
        let mut start = self.cursor;
        while start > 0 && self.chars[start - 1].is_whitespace() {
            start -= 1;
        }
        while start > 0 && !self.chars[start - 1].is_whitespace() {
            start -= 1;
        }
        self.chars.drain(start..self.cursor);
        self.cursor = start;
        self.history_pos = None;
    }

    /// `<Up>` (`:h c_CTRL-P`'s arrow-key spelling): recalls the previous
    /// (older) entry of `history` — the most recent one on the first
    /// press, stashing whatever was typed so far as [`Self::draft`] so
    /// [`Self::history_down`] can restore it. A no-op once already on
    /// `history`'s very first (oldest) entry, or when `history` is empty.
    pub fn history_up(&mut self, history: &[String]) {
        if history.is_empty() {
            return;
        }
        let next = match self.history_pos {
            None => {
                self.draft = Some(self.text());
                history.len() - 1
            }
            Some(0) => return,
            Some(n) => n - 1,
        };
        self.set_text(&history[next]);
        self.history_pos = Some(next);
    }

    /// `<Down>` (`:h c_CTRL-N`'s arrow-key spelling): recalls the next
    /// (newer) entry of `history`, or — once past the newest — restores
    /// [`Self::draft`]. A no-op when [`Self::history_up`] was never
    /// called since the last edit.
    pub fn history_down(&mut self, history: &[String]) {
        match self.history_pos {
            None => {}
            Some(n) if n + 1 < history.len() => {
                self.set_text(&history[n + 1]);
                self.history_pos = Some(n + 1);
            }
            Some(_) => {
                let draft = self.draft.take().unwrap_or_default();
                self.set_text(&draft);
                self.history_pos = None;
            }
        }
    }

    fn set_text(&mut self, text: &str) {
        self.chars = text.chars().collect();
        self.cursor = self.chars.len();
    }

    pub fn is_search(&self) -> bool {
        self.kind.is_search()
    }
}

/// The style every search match is painted with: a fixed highlight,
/// independent of any theme — same as the hand-picked colours a
/// [`super::Highlighter`] closure already supplies on its own spans.
/// A themed decoration layer wired generically into paint (alongside
/// diagnostics/gutter signs/blame/…) is later work; this is a
/// deliberately simpler, self-contained span for this widget's own
/// incremental-highlight feature.
fn search_match_style() -> EditorStyle {
    EditorStyle {
        fg: Color::rgb(0, 0, 0),
        bg: Some(Color::rgb(255, 224, 0)),
        bold: false,
        italic: false,
        font_scale: 1.0,
    }
}

/// Turns `quadraui_editor::line_matches`'s byte-range matches into
/// styled spans ready to merge into
/// [`crate::primitives::editor::EditorLine::spans`] alongside whatever a
/// [`super::Highlighter`] produced for the same line.
pub(super) fn match_spans(matches: Vec<(usize, usize)>) -> Vec<EditorStyledSpan> {
    let style = search_match_style();
    matches
        .into_iter()
        .map(|(start_byte, end_byte)| EditorStyledSpan {
            start_byte,
            end_byte,
            style,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(text: &str) -> Prompt {
        let mut prompt = Prompt::new(PromptKind::Command);
        for c in text.chars() {
            prompt.push(c);
        }
        prompt
    }

    #[test]
    fn left_right_move_the_insert_point_without_changing_the_text() {
        let mut prompt = typed("s/a/b/");
        prompt.move_left();
        prompt.move_left();
        prompt.push('X');
        assert_eq!(prompt.text(), "s/a/Xb/");
        prompt.move_right();
        prompt.move_right();
        prompt.push('Y');
        assert_eq!(prompt.text(), "s/a/Xb/Y");
    }

    #[test]
    fn home_and_end_jump_to_the_lines_ends() {
        let mut prompt = typed("abc");
        prompt.move_home();
        prompt.push('X');
        assert_eq!(prompt.text(), "Xabc");
        prompt.move_end();
        prompt.push('Y');
        assert_eq!(prompt.text(), "XabcY");
    }

    #[test]
    fn backspace_removes_before_the_cursor_not_always_the_end() {
        let mut prompt = typed("abc");
        prompt.move_left();
        assert!(!prompt.backspace());
        assert_eq!(prompt.text(), "ac");
    }

    #[test]
    fn backspace_at_column_zero_with_text_present_is_a_no_op_not_a_cancel() {
        let mut prompt = typed("abc");
        prompt.move_home();
        assert!(!prompt.backspace());
        assert_eq!(prompt.text(), "abc");
    }

    #[test]
    fn backspace_on_an_empty_line_reports_cancel() {
        let mut prompt = Prompt::new(PromptKind::Command);
        assert!(prompt.backspace());
    }

    #[test]
    fn ctrl_u_kills_from_the_start_up_to_the_cursor() {
        let mut prompt = typed("s/foo/bar/");
        prompt.move_left();
        prompt.move_left();
        prompt.kill_to_start();
        assert_eq!(prompt.text(), "r/");
        assert_eq!(prompt.cursor(), 0);
    }

    #[test]
    fn ctrl_w_kills_the_word_before_the_cursor() {
        let mut prompt = typed("s/foo bar/baz/");
        prompt.kill_word_back();
        // One non-whitespace run back to the space before "bar" — Ctrl-W
        // does not stop at punctuation, only at whitespace.
        assert_eq!(prompt.text(), "s/foo ");
    }

    #[test]
    fn ctrl_w_skips_trailing_whitespace_before_the_word_it_kills() {
        let mut prompt = typed("foo bar   ");
        prompt.kill_word_back();
        assert_eq!(prompt.text(), "foo ");
    }

    #[test]
    fn history_up_recalls_entries_newest_first_and_stashes_the_draft() {
        let history = vec!["s/a/b/".to_string(), "g/x/d".to_string()];
        let mut prompt = typed("not yet submitted");
        prompt.history_up(&history);
        assert_eq!(prompt.text(), "g/x/d");
        prompt.history_up(&history);
        assert_eq!(prompt.text(), "s/a/b/");
        // Already at the oldest entry — another `<Up>` is a no-op.
        prompt.history_up(&history);
        assert_eq!(prompt.text(), "s/a/b/");
    }

    #[test]
    fn history_down_past_the_newest_entry_restores_the_draft() {
        let history = vec!["s/a/b/".to_string()];
        let mut prompt = typed("my own draft");
        prompt.history_up(&history);
        assert_eq!(prompt.text(), "s/a/b/");
        prompt.history_down(&history);
        assert_eq!(prompt.text(), "my own draft");
    }

    #[test]
    fn typing_after_a_history_recall_starts_a_fresh_entry() {
        let history = vec!["s/a/b/".to_string()];
        let mut prompt = typed("");
        prompt.history_up(&history);
        prompt.push('!');
        assert_eq!(prompt.text(), "s/a/b/!");
        // No longer tracking a history position, so `<Down>` is a no-op.
        prompt.history_down(&history);
        assert_eq!(prompt.text(), "s/a/b/!");
    }
}
