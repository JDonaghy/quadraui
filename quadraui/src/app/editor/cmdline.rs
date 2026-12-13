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
/// backspace handling never has to worry about splitting a multi-byte
/// character off the end.
///
/// Holds no cursor position of its own — unlike the session's own
/// multi-line editing, this crate's current scope keeps the prompt's own
/// edit point pinned to the end of the line (append/backspace only); a
/// left/right/Home/End-editable command line is later work, not needed
/// for `:s/a/b/`-style one-shot commands or a search pattern.
#[derive(Clone, Debug)]
pub(super) struct Prompt {
    pub kind: PromptKind,
    chars: Vec<char>,
}

impl Prompt {
    pub fn new(kind: PromptKind) -> Self {
        Self {
            kind,
            chars: Vec::new(),
        }
    }

    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    pub fn push(&mut self, c: char) {
        self.chars.push(c);
    }

    /// Removes the last character, reporting whether the line was
    /// already empty (the caller's cue to cancel the prompt instead —
    /// vim's own convention for backspacing an empty command/search
    /// line).
    pub fn backspace(&mut self) -> bool {
        self.chars.pop().is_none()
    }

    pub fn is_search(&self) -> bool {
        self.kind.is_search()
    }
}

/// The style every search match is painted with: a fixed highlight,
/// independent of any theme — same as the hand-picked colours a
/// [`super::Highlighter`] closure already supplies on its own spans.
/// `quadraui-editor`'s themed decoration-layer story
/// (`Decorations::search_matches`, wired into paint generically
/// alongside diagnostics/gutter signs/blame/…, is `quadraui`#3271's
/// job) is later work; this is a deliberately simpler, self-contained
/// span for this widget's own incremental-highlight feature.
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
