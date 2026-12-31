//! The `:` command line and `/`/`?` search prompt [`super::EditorWidget`]
//! opens on top of its session.
//!
//! [`Prompt`] is the transient single-line buffer while one is open —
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
/// editing handling never has to worry about splitting a multi-byte
/// character off the end, plus an editable cursor position (a char
/// index into `chars`, `0..=chars.len()`) and whatever history browsing
/// ([`Self::history_up`]/[`Self::history_down`]) is mid-way through.
#[derive(Clone, Debug)]
pub(super) struct Prompt {
    pub kind: PromptKind,
    chars: Vec<char>,
    cursor: usize,
    /// Set once `Up`/`Down` has browsed away from the line as typed:
    /// the history index currently shown, and the line exactly as typed
    /// before the first `Up` — restored once `Down` steps past the
    /// newest history entry again (vim's own `c_<Up>`/`c_<Down>`
    /// convention).
    history_browse: Option<(usize, Vec<char>)>,
}

impl Prompt {
    pub fn new(kind: PromptKind) -> Self {
        Self {
            kind,
            chars: Vec::new(),
            cursor: 0,
            history_browse: None,
        }
    }

    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    /// The cursor's byte offset into [`Self::text`], for a host painting
    /// an insert cursor on the prompt's own line.
    pub fn cursor_byte_offset(&self) -> usize {
        self.chars[..self.cursor].iter().map(|c| c.len_utf8()).sum()
    }

    /// Sets the line to `text`, cursor at its end — used to seed a
    /// prompt opened with a starting line already filled in (`'<,'>`
    /// from Visual mode) and by history browsing.
    pub fn set_text(&mut self, text: &str) {
        self.chars = text.chars().collect();
        self.cursor = self.chars.len();
    }

    /// Inserts `c` at the cursor, moving it one char forward. Typing
    /// always cancels any in-progress history browse — vim's own
    /// convention once a browsed line is edited.
    pub fn push(&mut self, c: char) {
        self.chars.insert(self.cursor, c);
        self.cursor += 1;
        self.history_browse = None;
    }

    /// Removes the character immediately before the cursor, reporting
    /// whether the line was already empty (the caller's cue to cancel
    /// the prompt instead — vim's own convention for backspacing an
    /// empty command/search line). At the start of a non-empty line
    /// this does nothing (nothing precedes the cursor to remove) and
    /// does not cancel — only an empty line does.
    pub fn backspace(&mut self) -> bool {
        if self.cursor == 0 {
            return self.chars.is_empty();
        }
        self.chars.remove(self.cursor - 1);
        self.cursor -= 1;
        self.history_browse = None;
        false
    }

    /// `Left`: moves the cursor one char back, stopping at the start.
    pub fn move_left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    /// `Right`: moves the cursor one char forward, stopping at the end.
    pub fn move_right(&mut self) {
        self.cursor = (self.cursor + 1).min(self.chars.len());
    }

    /// `Home`: moves the cursor to the start of the line.
    pub fn move_home(&mut self) {
        self.cursor = 0;
    }

    /// `End`: moves the cursor to the end of the line.
    pub fn move_end(&mut self) {
        self.cursor = self.chars.len();
    }

    /// `Ctrl-U` (`:h c_CTRL-U`): removes every character before the
    /// cursor on the line, leaving whatever's after it untouched.
    pub fn clear_to_start(&mut self) {
        self.chars.drain(..self.cursor);
        self.cursor = 0;
        self.history_browse = None;
    }

    /// `Ctrl-W` (`:h c_CTRL-W`): removes the word immediately before the
    /// cursor, not including trailing whitespace — first skipping any
    /// whitespace right before the cursor, then one run of either
    /// "word" (alphanumeric/`_`) or punctuation characters, whichever
    /// class the char right before the cursor at that point belongs to.
    pub fn delete_word_back(&mut self) {
        let mut start = self.cursor;
        while start > 0 && self.chars[start - 1].is_whitespace() {
            start -= 1;
        }
        if start > 0 {
            let word_class = is_word_char(self.chars[start - 1]);
            while start > 0
                && !self.chars[start - 1].is_whitespace()
                && is_word_char(self.chars[start - 1]) == word_class
            {
                start -= 1;
            }
        }
        self.chars.drain(start..self.cursor);
        self.cursor = start;
        self.history_browse = None;
    }

    /// `Up` (`:h c_<Up>`): replaces the line with the previous entry in
    /// `history` (oldest-first, same order [`super::EditorWidget`]
    /// appends submitted lines in), saving the line as typed so far on
    /// the first `Up` so [`Self::history_down`] can restore it. No-op
    /// once the oldest entry is already shown, or when `history` is
    /// empty.
    pub fn history_up(&mut self, history: &[String]) {
        if history.is_empty() {
            return;
        }
        let (current, draft) = match self.history_browse.take() {
            Some((index, draft)) => (Some(index), draft),
            None => (None, self.chars.clone()),
        };
        let next = match current {
            None => history.len() - 1,
            Some(index) => index.saturating_sub(1),
        };
        self.set_text(&history[next]);
        self.history_browse = Some((next, draft));
    }

    /// `Down` (`:h c_<Down>`): the opposite of [`Self::history_up`] —
    /// steps toward the newest entry, restoring the line as typed before
    /// the first `Up` once it steps past the newest one. No-op when no
    /// history browse is in progress.
    pub fn history_down(&mut self, history: &[String]) {
        let Some((index, draft)) = self.history_browse.take() else {
            return;
        };
        if index + 1 < history.len() {
            let next = index + 1;
            self.set_text(&history[next]);
            self.history_browse = Some((next, draft));
        } else {
            self.chars = draft;
            self.cursor = self.chars.len();
        }
    }

    pub fn is_search(&self) -> bool {
        self.kind.is_search()
    }
}

/// `Ctrl-W`'s word class (see [`Prompt::delete_word_back`]):
/// alphanumeric/`_` is one class, every other non-whitespace char
/// (punctuation) is the other — the same two-class split vim's own `w`/
/// `b` motions use for a "word" (as opposed to a "WORD").
fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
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
