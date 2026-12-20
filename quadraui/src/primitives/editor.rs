//! `Editor` primitive — code-editor viewport with gutter, syntax-
//! highlighted text, cursor, selections, diagnostics, and overlays.
//!
//! The data shape mirrors `vimcode::render::RenderedWindow` /
//! `RenderedLine` field-for-field. `Editor` implements
//! [`crate::Primitive`] and [`crate::Interactive`] (see `contract`): its
//! layout lives in `layout`, its cell painter in `paint_cells` and its
//! pixel painter, shared by every pixel backend, in `paint_pixels`.
//!
//! ## Module shape
//!
//! Supporting types (`DiagnosticSeverity`, `GitLineStatus`, `DiffLine`,
//! `CursorShape`, `SelectionKind`, `CursorPos`, `EditorSelection`,
//! `EditorCursor`, `Style`, `StyledSpan`, `DiagnosticMark`,
//! `SpellMark`) and `quadraui::Theme` editor-paint fields define the
//! editor's appearance. The `Editor` + `EditorLine` data structs form
//! the primitive's data layer; rasterisers consume them.
//!
//! ## `EditorStyledSpan` vs `quadraui::types::StyledSpan`
//!
//! `quadraui::types::StyledSpan` is owned-text and serde-friendly —
//! used by Lua-pluggable surfaces. This module's [`EditorStyledSpan`]
//! is byte-range based (offsets into the line's `raw_text`) — necessary
//! for editor paint where tree-sitter / LSP / search highlighting all
//! produce byte ranges. Both shapes coexist under distinct names.
//!
//! ## `EditorSelection::cols_on`
//!
//! Selection column-range math (mapping a buffer-coordinate
//! [`EditorSelection`] onto one [`EditorLine`]'s own segment-local
//! columns — handling wrapped segments, ghost-text continuation rows,
//! and diff-padding filler rows) is now the single source of truth;
//! every backend calls it and only converts the returned
//! [`SelectionCols`] to on-screen positions.

use crate::event::Rect;
use crate::types::{Color, WidgetId};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

/// Columns of blank gap painted before the first inline-annotation run,
/// on every backend. Matches Neovim's one-cell convention for
/// `virt_text_pos = "eol"` virtual text.
#[cfg(any(
    feature = "tui",
    feature = "gtk",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub(crate) const ANNOTATION_GAP_COLS: u16 = 1;

mod contract;
mod layout;
#[cfg(feature = "tui")]
pub(crate) mod paint_cells;
#[cfg(any(
    feature = "gtk",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub(crate) mod paint_pixels;

pub use contract::{EditorEvent, EditorState};
pub use layout::{EditorHit, EditorLayout, EditorPaintOptions};

// ─── DiagnosticSeverity ─────────────────────────────────────────────────────

/// LSP diagnostic severity, mirrored from `vimcode::core::lsp::DiagnosticSeverity`.
///
/// Values match the LSP wire format (1–4). Vimcode-side adapter at the
/// rasteriser boundary maps `lsp::DiagnosticSeverity` ↔ this enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum DiagnosticSeverity {
    Error = 1,
    Warning = 2,
    Information = 3,
    Hint = 4,
}

// ─── GitLineStatus ──────────────────────────────────────────────────────────

/// Per-line git diff status, mirrored from `vimcode::core::git::GitLineStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum GitLineStatus {
    Added,
    Modified,
    /// Lines were deleted at this position (rasteriser draws `▾`).
    Deleted,
}

// ─── DiffLine ───────────────────────────────────────────────────────────────

/// Per-line two-way-diff status, mirrored from
/// `vimcode::core::engine::DiffLine`. `None` on `EditorLine.diff_status`
/// means diff mode is not active for the line's window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum DiffLine {
    Same,
    Added,
    Removed,
    /// Filler line inserted for alignment — no buffer content.
    Padding,
}

// ─── CursorShape ────────────────────────────────────────────────────────────

/// Shape of the editor cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum CursorShape {
    /// Filled block (Normal / Visual modes).
    Block,
    /// Thin vertical bar (Insert mode).
    Bar,
    /// Underline (pending replace-char `r` command).
    Underline,
}

// ─── SelectionKind ──────────────────────────────────────────────────────────

/// Visual-selection mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum SelectionKind {
    Char,
    Line,
    Block,
}

// ─── CursorPos ──────────────────────────────────────────────────────────────

/// Cursor position within the visible window area (view-line + char column).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct CursorPos {
    /// Index into `Editor.lines` (0 = topmost visible line).
    pub view_line: usize,
    /// Column (character index within the line).
    pub col: usize,
}

// ─── EditorCursor ───────────────────────────────────────────────────────────

/// Primary cursor: position plus shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct EditorCursor {
    pub pos: CursorPos,
    pub shape: CursorShape,
}

// ─── EditorSelection ────────────────────────────────────────────────────────

/// A normalised visual-selection range (start ≤ end) in buffer coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct EditorSelection {
    pub kind: SelectionKind,
    /// First selected buffer line.
    pub start_line: usize,
    /// First selected column (Char / Block; ignored for Line).
    pub start_col: usize,
    /// Last selected buffer line (inclusive).
    pub end_line: usize,
    /// Last selected column (Char / Block; ignored for Line).
    pub end_col: usize,
}

/// Segment-local column range that an [`EditorSelection`] highlights on
/// one [`EditorLine`], returned by [`EditorSelection::cols_on`].
///
/// `start`/`end` are half-open `[start, end)` character-column offsets
/// *within this visual segment's own text* (i.e. already adjusted for
/// `segment_col_offset` — subtract nothing further, they're ready to
/// hand to a per-character x-position lookup on `line.raw_text`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SelectionCols {
    pub start: usize,
    pub end: usize,
    /// True when the selection continues past this segment's own text —
    /// either onto a later buffer line, or (for a wrapped line) onto the
    /// next visual segment of the same buffer line — rather than ending
    /// exactly at `end`. Always `true` for [`SelectionKind::Line`] (a
    /// line selection always highlights the full row, independent of
    /// text length).
    ///
    /// Backends that measure text at pixel resolution (GTK/macOS) use
    /// this to decide whether to extend the highlight rectangle to the
    /// full rendered line width instead of stopping at the last
    /// character's edge. Backends that paint per fixed-width cell
    /// (TUI/Win) can ignore it — `end` already caps at the segment's own
    /// character count, which is all they need.
    pub extends_beyond: bool,
}

impl EditorSelection {
    /// Column range this selection highlights on `line`, or `None` if
    /// this visual row shows no part of the selection — outside
    /// `[start_line, end_line]`, a ghost-text continuation row (virtual,
    /// no buffer columns), or a diff-padding filler row (no buffer
    /// content to select).
    ///
    /// Single source of truth for selection column math; callers only
    /// need to convert the returned columns to on-screen x positions.
    pub fn cols_on(&self, line: &EditorLine) -> Option<SelectionCols> {
        if line.is_ghost_continuation || line.diff_status == Some(DiffLine::Padding) {
            return None;
        }
        let line_idx = line.line_idx;
        if line_idx < self.start_line || line_idx > self.end_line {
            return None;
        }

        let seg_offset = line.segment_col_offset;
        // `.max(1)`: an empty segment (a blank buffer line, or a wrapped
        // line's tail segment whose text ends exactly on the wrap
        // boundary) still gets one highlighted column when a Char/Block
        // selection passes through it — matches the convention of
        // showing at least a cursor-width highlight on a blank selected
        // line, rather than silently skipping it.
        let char_count = line.raw_text.trim_end_matches('\n').chars().count().max(1);
        let seg_end = seg_offset + char_count;

        let (buf_start, buf_end) = match self.kind {
            SelectionKind::Line => (0usize, usize::MAX),
            SelectionKind::Char => {
                let start = if line_idx == self.start_line {
                    self.start_col
                } else {
                    0
                };
                let end = if line_idx == self.end_line {
                    self.end_col + 1
                } else {
                    usize::MAX
                };
                (start, end)
            }
            SelectionKind::Block => (self.start_col, self.end_col + 1),
        };

        // Entirely before or after this segment's own columns.
        if buf_start >= seg_end && buf_end != usize::MAX {
            return None;
        }
        if buf_end <= seg_offset {
            return None;
        }

        let start = buf_start.saturating_sub(seg_offset);
        let end = if buf_end == usize::MAX {
            char_count
        } else {
            buf_end.saturating_sub(seg_offset).min(char_count)
        };
        if start >= end {
            return None;
        }
        let extends_beyond = end >= char_count && buf_end > seg_end;

        Some(SelectionCols {
            start,
            end,
            extends_beyond,
        })
    }
}

// ─── Style ──────────────────────────────────────────────────────────────────

/// Per-span text style used by the editor's byte-range
/// [`EditorStyledSpan`]. Mirrors `vimcode::render::Style`, with
/// `font_scale` narrowed from `f64` → `f32` so derives of
/// `PartialEq` / `Serialize` work without `Eq` blocking us.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Style {
    pub fg: Color,
    pub bg: Option<Color>,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    /// Font scale factor (1.0 = normal). Every pixel backend (GTK, macOS,
    /// Win) paints the span at this multiple of the editor font's size,
    /// measures caret, selection and underline positions with it, and
    /// grows the line's text box to its tallest span; the row pitch stays
    /// uniform. The TUI cell grid cannot scale glyphs and paints the span
    /// one cell per column.
    pub font_scale: f32,
}

// ─── EditorStyledSpan (byte-range) ──────────────────────────────────────────

/// A styled byte-range within a line's text.
///
/// `start_byte` and `end_byte` are offsets into the
/// `EditorLine.raw_text` of the line that owns the span. The byte-range
/// form is necessary because tree-sitter / LSP / search highlighting
/// all produce byte ranges; converting to owned-text spans (the shape
/// of `quadraui::types::StyledSpan`) would lose alignment with these
/// upstream sources.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct EditorStyledSpan {
    pub start_byte: usize,
    pub end_byte: usize,
    pub style: Style,
}

// ─── AnnotationRun ──────────────────────────────────────────────────────────

/// One independently-coloured run of an [`EditorLine`]'s inline
/// annotation (virtual text, each chunk carrying its own `hl_group`
/// upstream). `fg` falls back to `theme.annotation_fg` when `None`,
/// matching the single-string `EditorLine::annotation` shape this
/// supersedes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AnnotationRun {
    pub text: String,
    #[serde(default)]
    pub fg: Option<Color>,
}

// ─── DiagnosticMark ─────────────────────────────────────────────────────────

/// LSP diagnostic span on one line — drives inline underline / squiggle
/// painting plus tooltip-on-hover. `start_col` / `end_col` are character
/// indices within the line's `raw_text`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct DiagnosticMark {
    pub start_col: usize,
    pub end_col: usize,
    pub severity: DiagnosticSeverity,
    pub message: String,
}

// ─── SpellMark ──────────────────────────────────────────────────────────────

/// Misspelled-word span on one line — drives spell-check underline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SpellMark {
    pub start_col: usize,
    pub end_col: usize,
}

// ─── EditorLine ─────────────────────────────────────────────────────────────

/// One visible line in an [`Editor`] viewport, ready for the rasteriser.
///
/// Field shapes mirror `vimcode::render::RenderedLine` field-for-field
/// (verbatim port). The vimcode-side adapter at the rasteriser
/// boundary builds an `EditorLine` from a `RenderedLine` per frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct EditorLine {
    /// Raw UTF-8 text (may include a trailing `\n`).
    pub raw_text: String,
    /// Pre-formatted gutter text (e.g. `"  42"` / `"   3"`).
    /// Empty when line numbers are disabled.
    pub gutter_text: String,
    /// Syntax-highlight + search-match spans (byte-offset based, into
    /// `raw_text`).
    pub spans: Vec<EditorStyledSpan>,
    /// Buffer line index this rendered row corresponds to. Used by
    /// click handlers to map screen row → buffer line.
    pub line_idx: usize,
    /// True when the cursor is on this line (drives gutter highlight).
    #[serde(default)]
    pub is_current_line: bool,
    /// True when this is the header of a closed fold.
    #[serde(default)]
    pub is_fold_header: bool,
    /// Number of lines hidden in the fold (0 unless `is_fold_header`).
    #[serde(default)]
    pub folded_line_count: usize,
    /// Git diff status (`Added` / `Modified` / `Deleted`). `None` when
    /// the buffer is not git-tracked or the line is unchanged.
    #[serde(default)]
    pub git_diff: Option<GitLineStatus>,
    /// Two-way diff status. `None` when diff mode is off.
    #[serde(default)]
    pub diff_status: Option<DiffLine>,
    /// LSP diagnostic spans on this line (may be empty).
    #[serde(default)]
    pub diagnostics: Vec<DiagnosticMark>,
    /// Spell-check error spans on this line (may be empty).
    #[serde(default)]
    pub spell_errors: Vec<SpellMark>,
    /// True when there is a DAP breakpoint set on this line.
    #[serde(default)]
    pub is_breakpoint: bool,
    /// True when the breakpoint has a condition / hit count / log
    /// message (rasteriser draws ◆ instead of ●).
    #[serde(default)]
    pub is_conditional_bp: bool,
    /// True when the DAP adapter is currently stopped at this line.
    #[serde(default)]
    pub is_dap_current: bool,
    /// True when this row is a wrap-continuation (the 2nd+ visual row
    /// of a long buffer line). The line number belongs to the
    /// preceding non-continuation row; `gutter_text` is blank.
    #[serde(default)]
    pub is_wrap_continuation: bool,
    /// Character offset within the buffer line where this visual
    /// segment begins. 0 for non-wrapped lines and the first visual
    /// segment of a wrapped line.
    #[serde(default)]
    pub segment_col_offset: usize,
    /// Inline annotation (virtual text — git blame, plugin output,
    /// etc.) shown after line content in `annotation_fg`. Ignored when
    /// `annotation_runs` is non-empty; kept for callers that paint one
    /// ambient-coloured string. Read it through
    /// [`EditorLine::resolved_annotation_runs`], never directly.
    #[serde(default)]
    pub annotation: Option<String>,
    /// Independently-coloured inline annotation runs — virtual text
    /// whose chunks each carry their own colour (e.g. one per
    /// `hl_group`). Each run's `fg` falls back to `theme.annotation_fg`
    /// when `None`. Takes priority over `annotation` when non-empty;
    /// both backends paint through
    /// [`EditorLine::resolved_annotation_runs`].
    #[serde(default)]
    pub annotation_runs: Vec<AnnotationRun>,
    /// AI ghost text shown after the cursor on this line (Insert
    /// mode). Rendered in `ghost_text_fg`.
    #[serde(default)]
    pub ghost_suffix: Option<String>,
    /// True for virtual rows showing AI completion continuation lines.
    /// `raw_text` is empty; the full text is in `ghost_suffix` and
    /// rasterisers paint it from the left edge of the content area.
    #[serde(default)]
    pub is_ghost_continuation: bool,
    /// Column positions where indent-guide rules should be drawn.
    /// Empty when the `indent_guides` setting is off.
    #[serde(default)]
    pub indent_guides: Vec<usize>,
    /// Column positions where the colorcolumn background should be
    /// painted.
    #[serde(default)]
    pub colorcolumns: Vec<usize>,
}

impl EditorLine {
    /// Runs to paint for this line's inline annotation: `annotation_runs`
    /// when non-empty, otherwise `annotation` as a single run with no
    /// explicit colour — paints in `theme.annotation_fg`, preserving
    /// every caller that still sets the plain-string field. Both
    /// backends paint through this, never `annotation`/`annotation_runs`
    /// directly.
    pub fn resolved_annotation_runs(&self) -> Cow<'_, [AnnotationRun]> {
        if !self.annotation_runs.is_empty() {
            Cow::Borrowed(&self.annotation_runs)
        } else if let Some(text) = &self.annotation {
            Cow::Owned(vec![AnnotationRun {
                text: text.clone(),
                fg: None,
            }])
        } else {
            Cow::Borrowed(&[])
        }
    }
}

// ─── Editor ─────────────────────────────────────────────────────────────────

/// Declarative description of one editor viewport (window / pane).
///
/// Mirrors `vimcode::render::RenderedWindow` field-for-field.
///
/// **Adding a field here is a breaking change** — this struct is
/// `#[non_exhaustive]` to require use of [`Editor::new`] plus the
/// `with_*` builder methods (besides `id`/`rect`) and a `Default` impl.
///
/// # Examples
///
/// ```
/// use quadraui::{Editor, EditorHit, EditorLine, Rect, WidgetId};
///
/// let line = EditorLine {
///     raw_text: "fn main() {}\n".to_string(),
///     gutter_text: "  1".to_string(),
///     spans: vec![],
///     line_idx: 0,
///     is_current_line: true,
///     is_fold_header: false,
///     folded_line_count: 0,
///     git_diff: None,
///     diff_status: None,
///     diagnostics: vec![],
///     spell_errors: vec![],
///     is_breakpoint: false,
///     is_conditional_bp: false,
///     is_dap_current: false,
///     is_wrap_continuation: false,
///     segment_col_offset: 0,
///     annotation: None,
///     annotation_runs: vec![],
///     ghost_suffix: None,
///     is_ghost_continuation: false,
///     indent_guides: vec![],
///     colorcolumns: vec![],
/// };
///
/// let rect = Rect::new(0.0, 0.0, 80.0, 24.0);
/// let editor = Editor::new(WidgetId::new("editor:main"), rect)
///     .with_lines(vec![line])
///     .with_total_lines(1)
///     .with_gutter_char_width(3);
///
/// let layout = editor.layout(rect, 1.0, 1.0);
/// match layout.hit_test(5.0, 0.0) {
///     EditorHit::BufferPos { line, .. } => assert_eq!(line, 0),
///     other => panic!("expected a buffer-position hit, got {other:?}"),
/// }
/// ```
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Editor {
    pub id: WidgetId,
    /// Pixel-space rectangle (used by GTK / Win-GUI; TUI ignores).
    pub rect: Rect,
    /// Visible lines, one per row.
    pub lines: Vec<EditorLine>,
    /// Primary cursor (position + shape). `None` when scrolled
    /// off-screen.
    #[serde(default)]
    pub cursor: Option<EditorCursor>,
    /// Secondary cursor positions for multi-cursor (Alt-D). Drawn as
    /// dimmed blocks.
    #[serde(default)]
    pub extra_cursors: Vec<CursorPos>,
    /// Active visual selection.
    #[serde(default)]
    pub selection: Option<EditorSelection>,
    /// Extra selections for Ctrl+D word-multi-cursor.
    #[serde(default)]
    pub extra_selections: Vec<EditorSelection>,
    /// Transient post-yank flash region. `None` when no flash active.
    #[serde(default)]
    pub yank_highlight: Option<EditorSelection>,
    /// Index of the first visible buffer line.
    pub scroll_top: usize,
    /// Number of character columns scrolled horizontally.
    #[serde(default)]
    pub scroll_left: usize,
    /// Total lines in the buffer (drives vertical scrollbar geometry).
    pub total_lines: usize,
    /// Max line length in the buffer (character cells, excl. trailing
    /// newline). Drives horizontal scrollbar.
    #[serde(default)]
    pub max_col: usize,
    /// Width of the line-number gutter in *character cells* (0 = no
    /// gutter). GTK multiplies by `char_width` to get pixels.
    #[serde(default)]
    pub gutter_char_width: usize,
    /// Whether this is the focused window.
    pub is_active: bool,
    /// Whether to render with the slightly-different active-window
    /// background — only true when `is_active` AND there are multiple
    /// windows. Drives the rasteriser's choice between
    /// `theme.editor_active_background` and `theme.background`.
    pub show_active_bg: bool,
    /// Whether the buffer has git diff data (controls git column).
    pub has_git_diff: bool,
    /// Whether to show the breakpoint gutter column.
    pub has_breakpoints: bool,
    /// Per-line worst diagnostic severity. Used for gutter icons.
    #[serde(default)]
    pub diagnostic_gutter: HashMap<usize, DiagnosticSeverity>,
    /// Lines with available LSP code actions (lightbulb gutter glyph).
    #[serde(default)]
    pub code_action_lines: HashSet<usize>,
    /// Bracket-pair positions to highlight (cursor bracket + match).
    /// Each `(view_line, col)`. Up to 2 entries.
    #[serde(default)]
    pub bracket_match_positions: Vec<(usize, usize)>,
    /// Indent-guide column highlighted as "active" (cursor's scope).
    #[serde(default)]
    pub active_indent_col: Option<usize>,
    /// Tab stop width for expanding `\t` to spaces (TUI rendering).
    pub tabstop: usize,
    /// Whether to draw cursorline highlight.
    pub cursorline: bool,
    /// Glyph the rasteriser draws in the gutter for lines with an
    /// available LSP code action. The host computes this from its
    /// icon registry per frame so nerd-font / fallback toggles
    /// propagate without the rasteriser depending on a host icon
    /// module. Apps without code-action icons can leave this at
    /// `'\0'` and the rasteriser skips painting.
    #[serde(default = "default_lightbulb_glyph")]
    pub lightbulb_glyph: char,
    /// Scrollbar and reserved-strip geometry — see [`EditorPaintOptions`].
    #[serde(default)]
    pub paint_options: EditorPaintOptions,
}

fn default_lightbulb_glyph() -> char {
    '!'
}

/// An editor viewport with no content and every optional/overlay field at
/// its empty default — the `new(required…)`/`with_*`/`Default` trio
/// that lets a consumer build an `Editor` without an
/// exhaustive struct literal. `tabstop` defaults to `4` and
/// `lightbulb_glyph` to `'!'`, matching [`default_lightbulb_glyph`] and
/// every existing call site's convention — not derived-`Default`'s `0`
/// / `'\0'`.
impl Default for Editor {
    fn default() -> Self {
        Self::new(WidgetId::new(String::new()), Rect::default())
    }
}

impl Editor {
    /// An editor viewport at `rect` with no lines, no cursor, and no
    /// overlays — chain `with_*` to fill it in.
    pub fn new(id: WidgetId, rect: Rect) -> Self {
        Self {
            id,
            rect,
            lines: Vec::new(),
            cursor: None,
            extra_cursors: Vec::new(),
            selection: None,
            extra_selections: Vec::new(),
            yank_highlight: None,
            scroll_top: 0,
            scroll_left: 0,
            total_lines: 0,
            max_col: 0,
            gutter_char_width: 0,
            is_active: false,
            show_active_bg: false,
            has_git_diff: false,
            has_breakpoints: false,
            diagnostic_gutter: HashMap::new(),
            code_action_lines: HashSet::new(),
            bracket_match_positions: Vec::new(),
            active_indent_col: None,
            tabstop: 4,
            cursorline: false,
            lightbulb_glyph: default_lightbulb_glyph(),
            paint_options: EditorPaintOptions::default(),
        }
    }

    /// Replace [`Self::lines`].
    #[must_use]
    pub fn with_lines(mut self, lines: Vec<EditorLine>) -> Self {
        self.lines = lines;
        self
    }

    /// Set [`Self::cursor`].
    #[must_use]
    pub fn with_cursor(mut self, cursor: EditorCursor) -> Self {
        self.cursor = Some(cursor);
        self
    }

    /// Replace [`Self::extra_cursors`].
    #[must_use]
    pub fn with_extra_cursors(mut self, extra_cursors: Vec<CursorPos>) -> Self {
        self.extra_cursors = extra_cursors;
        self
    }

    /// Set [`Self::selection`].
    #[must_use]
    pub fn with_selection(mut self, selection: EditorSelection) -> Self {
        self.selection = Some(selection);
        self
    }

    /// Replace [`Self::extra_selections`].
    #[must_use]
    pub fn with_extra_selections(mut self, extra_selections: Vec<EditorSelection>) -> Self {
        self.extra_selections = extra_selections;
        self
    }

    /// Set [`Self::yank_highlight`].
    #[must_use]
    pub fn with_yank_highlight(mut self, yank_highlight: EditorSelection) -> Self {
        self.yank_highlight = Some(yank_highlight);
        self
    }

    /// Set [`Self::scroll_top`].
    #[must_use]
    pub fn with_scroll_top(mut self, scroll_top: usize) -> Self {
        self.scroll_top = scroll_top;
        self
    }

    /// Set [`Self::scroll_left`].
    #[must_use]
    pub fn with_scroll_left(mut self, scroll_left: usize) -> Self {
        self.scroll_left = scroll_left;
        self
    }

    /// Set [`Self::total_lines`].
    #[must_use]
    pub fn with_total_lines(mut self, total_lines: usize) -> Self {
        self.total_lines = total_lines;
        self
    }

    /// Set [`Self::max_col`].
    #[must_use]
    pub fn with_max_col(mut self, max_col: usize) -> Self {
        self.max_col = max_col;
        self
    }

    /// Set [`Self::gutter_char_width`].
    #[must_use]
    pub fn with_gutter_char_width(mut self, gutter_char_width: usize) -> Self {
        self.gutter_char_width = gutter_char_width;
        self
    }

    /// Set [`Self::is_active`].
    #[must_use]
    pub fn with_is_active(mut self, is_active: bool) -> Self {
        self.is_active = is_active;
        self
    }

    /// Set [`Self::show_active_bg`].
    #[must_use]
    pub fn with_show_active_bg(mut self, show_active_bg: bool) -> Self {
        self.show_active_bg = show_active_bg;
        self
    }

    /// Set [`Self::has_git_diff`].
    #[must_use]
    pub fn with_has_git_diff(mut self, has_git_diff: bool) -> Self {
        self.has_git_diff = has_git_diff;
        self
    }

    /// Set [`Self::has_breakpoints`].
    #[must_use]
    pub fn with_has_breakpoints(mut self, has_breakpoints: bool) -> Self {
        self.has_breakpoints = has_breakpoints;
        self
    }

    /// Replace [`Self::diagnostic_gutter`].
    #[must_use]
    pub fn with_diagnostic_gutter(
        mut self,
        diagnostic_gutter: HashMap<usize, DiagnosticSeverity>,
    ) -> Self {
        self.diagnostic_gutter = diagnostic_gutter;
        self
    }

    /// Replace [`Self::code_action_lines`].
    #[must_use]
    pub fn with_code_action_lines(mut self, code_action_lines: HashSet<usize>) -> Self {
        self.code_action_lines = code_action_lines;
        self
    }

    /// Replace [`Self::bracket_match_positions`].
    #[must_use]
    pub fn with_bracket_match_positions(
        mut self,
        bracket_match_positions: Vec<(usize, usize)>,
    ) -> Self {
        self.bracket_match_positions = bracket_match_positions;
        self
    }

    /// Set [`Self::active_indent_col`].
    #[must_use]
    pub fn with_active_indent_col(mut self, active_indent_col: usize) -> Self {
        self.active_indent_col = Some(active_indent_col);
        self
    }

    /// Set [`Self::tabstop`].
    #[must_use]
    pub fn with_tabstop(mut self, tabstop: usize) -> Self {
        self.tabstop = tabstop;
        self
    }

    /// Set [`Self::cursorline`].
    #[must_use]
    pub fn with_cursorline(mut self, cursorline: bool) -> Self {
        self.cursorline = cursorline;
        self
    }

    /// Set [`Self::lightbulb_glyph`].
    #[must_use]
    pub fn with_lightbulb_glyph(mut self, lightbulb_glyph: char) -> Self {
        self.lightbulb_glyph = lightbulb_glyph;
        self
    }

    /// Set [`Self::paint_options`].
    #[must_use]
    pub fn with_paint_options(mut self, paint_options: EditorPaintOptions) -> Self {
        self.paint_options = paint_options;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_line_default_constructible_via_serde() {
        // A minimal-ish `EditorLine` round-trips through serde with
        // its #[serde(default)] fields populated by their natural
        // defaults — proves the field set is plugin-friendly.
        let json = r#"{ "raw_text": "fn main() {}",
                       "gutter_text": "  1",
                       "spans": [],
                       "line_idx": 0 }"#;
        let line: EditorLine = serde_json::from_str(json).expect("EditorLine deserialise");
        assert_eq!(line.raw_text, "fn main() {}");
        assert_eq!(line.line_idx, 0);
        assert!(!line.is_current_line);
        assert!(line.diagnostics.is_empty());
        assert!(line.indent_guides.is_empty());
    }

    #[test]
    fn editor_round_trips_through_serde() {
        let editor = Editor {
            id: "editor:0".into(),
            rect: Rect::new(0.0, 0.0, 800.0, 600.0),
            lines: vec![EditorLine {
                raw_text: "let x = 1;".into(),
                gutter_text: "  1".into(),
                spans: vec![EditorStyledSpan {
                    start_byte: 0,
                    end_byte: 3,
                    style: Style {
                        fg: Color::rgb(200, 200, 200),
                        bg: None,
                        bold: false,
                        italic: false,
                        font_scale: 1.0,
                    },
                }],
                line_idx: 0,
                is_current_line: true,
                is_fold_header: false,
                folded_line_count: 0,
                git_diff: Some(GitLineStatus::Added),
                diff_status: None,
                diagnostics: vec![],
                spell_errors: vec![],
                is_breakpoint: false,
                is_conditional_bp: false,
                is_dap_current: false,
                is_wrap_continuation: false,
                segment_col_offset: 0,
                annotation: None,
                annotation_runs: Vec::new(),
                ghost_suffix: None,
                is_ghost_continuation: false,
                indent_guides: vec![],
                colorcolumns: vec![],
            }],
            cursor: Some(EditorCursor {
                pos: CursorPos {
                    view_line: 0,
                    col: 4,
                },
                shape: CursorShape::Block,
            }),
            extra_cursors: vec![],
            selection: None,
            extra_selections: vec![],
            yank_highlight: None,
            scroll_top: 0,
            scroll_left: 0,
            total_lines: 1,
            max_col: 10,
            gutter_char_width: 3,
            is_active: true,
            show_active_bg: false,
            has_git_diff: true,
            has_breakpoints: false,
            diagnostic_gutter: HashMap::new(),
            code_action_lines: HashSet::new(),
            bracket_match_positions: vec![],
            active_indent_col: None,
            tabstop: 4,
            cursorline: true,
            lightbulb_glyph: '!',
            paint_options: Default::default(),
        };
        let json = serde_json::to_string(&editor).expect("Editor serialise");
        let back: Editor = serde_json::from_str(&json).expect("Editor deserialise");
        assert_eq!(back.lines.len(), 1);
        assert_eq!(back.lines[0].raw_text, "let x = 1;");
        assert!(matches!(back.lines[0].git_diff, Some(GitLineStatus::Added)));
        assert!(matches!(back.cursor.unwrap().shape, CursorShape::Block));
    }

    #[test]
    fn diagnostic_severity_lsp_order_preserved() {
        // Order Error < Warning < Information < Hint matches LSP
        // numeric ordering — important because vimcode picks the
        // worst severity per line by `min`.
        assert!(DiagnosticSeverity::Error < DiagnosticSeverity::Warning);
        assert!(DiagnosticSeverity::Warning < DiagnosticSeverity::Information);
        assert!(DiagnosticSeverity::Information < DiagnosticSeverity::Hint);
    }

    // ── EditorLayout + hit_test ─────────────────────────────────────

    fn make_editor(gutter_w: usize, total_lines: usize, max_col: usize) -> Editor {
        Editor {
            id: "ed".into(),
            rect: Rect::new(0.0, 0.0, 80.0, 24.0),
            lines: Vec::new(),
            cursor: None,
            extra_cursors: Vec::new(),
            selection: None,
            extra_selections: Vec::new(),
            yank_highlight: None,
            scroll_top: 0,
            scroll_left: 0,
            total_lines,
            max_col,
            gutter_char_width: gutter_w,
            is_active: true,
            show_active_bg: false,
            has_git_diff: false,
            has_breakpoints: false,
            diagnostic_gutter: HashMap::new(),
            code_action_lines: HashSet::new(),
            bracket_match_positions: Vec::new(),
            active_indent_col: None,
            tabstop: 4,
            cursorline: true,
            lightbulb_glyph: '!',
            paint_options: Default::default(),
        }
    }

    #[test]
    fn editor_layout_tui_basic_zones() {
        let ed = make_editor(4, 100, 40);
        let vp = Rect::new(0.0, 0.0, 80.0, 24.0);
        let l = ed.layout(vp, 1.0, 1.0);
        // Gutter: 4 cells wide.
        let g = l.gutter_bounds.unwrap();
        assert_eq!(g.x, 0.0);
        assert_eq!(g.width, 4.0);
        // Text area: 80 - 4(gutter) - 1(v_scrollbar) = 75
        assert_eq!(l.text_bounds.x, 4.0);
        assert_eq!(l.text_bounds.width, 75.0);
        // V-scrollbar present (100 lines > 24 rows).
        assert!(l.v_scrollbar_bounds.is_some());
        let vsb = l.v_scrollbar_bounds.unwrap();
        assert_eq!(vsb.x, 79.0);
        assert_eq!(vsb.width, 1.0);
    }

    /// A host running its own scroll affordance beside the editor (e.g.
    /// a minimap) can pass `EditorPaintOptions { suppress_v_scrollbar:
    /// true, .. }` to stop the editor from also reserving/painting a
    /// redundant vertical scrollbar column, even though the buffer still
    /// overflows the viewport. `layout()` (no options) must remain
    /// unaffected.
    #[test]
    fn editor_layout_with_options_suppress_v_scrollbar_overrides_overflow() {
        let ed = make_editor(4, 100, 40);
        let vp = Rect::new(0.0, 0.0, 80.0, 24.0);

        // Baseline: plain `layout()` still reserves the column.
        assert!(ed.layout(vp, 1.0, 1.0).v_scrollbar_bounds.is_some());

        let l = ed.layout_with_options(
            vp,
            1.0,
            1.0,
            EditorPaintOptions {
                suppress_v_scrollbar: true,
                ..Default::default()
            },
        );
        assert!(
            l.v_scrollbar_bounds.is_none(),
            "suppress_v_scrollbar should suppress the column even though total_lines overflows"
        );
        // The full width (minus gutter) goes back to text, exactly as
        // the no-overflow case below.
        assert_eq!(l.text_bounds.width, 76.0);
    }

    /// A host can override the vertical scrollbar's width via
    /// `layout_with_options_and_v_scrollbar_w` — e.g. to match VS Code's
    /// fixed 14px column regardless of `cell_width`. Both the reserved
    /// column's own width and the text area it narrows must reflect the
    /// override; `layout()` keeps the `cell_width` default.
    #[test]
    fn editor_layout_v_scrollbar_w_overrides_width() {
        let ed = make_editor(4, 100, 40);
        let vp = Rect::new(0.0, 0.0, 80.0, 24.0);

        // Baseline: plain `layout()` sizes the column at `cell_width` (1.0).
        let baseline = ed.layout(vp, 1.0, 1.0);
        let baseline_vsb = baseline.v_scrollbar_bounds.unwrap();
        assert_eq!(baseline_vsb.width, 1.0);
        assert_eq!(baseline.text_bounds.width, 75.0);

        let l = ed.layout_with_options_and_v_scrollbar_w(
            vp,
            1.0,
            1.0,
            EditorPaintOptions::default(),
            Some(14.0),
        );
        let vsb = l.v_scrollbar_bounds.expect("buffer overflows the viewport");
        assert_eq!(vsb.width, 14.0);
        // Scrollbar column stays pinned to the right edge.
        assert_eq!(vsb.x, vp.x + vp.width - 14.0);
        // Text area shrinks by the override width, not `cell_width`.
        assert_eq!(l.text_bounds.width, 80.0 - 4.0 - 14.0);
    }

    /// A `v_scrollbar_w` override has no column to size when the buffer
    /// fits the viewport (no scrollbar at all) or when
    /// `suppress_v_scrollbar` is set — in both cases it must be silently
    /// ignored, not force a column into existence.
    #[test]
    fn editor_layout_v_scrollbar_w_ignored_without_a_scrollbar() {
        let vp = Rect::new(0.0, 0.0, 80.0, 24.0);

        // Content fits: no scrollbar regardless of the override.
        let fits = make_editor(4, 10, 20);
        let l = fits.layout_with_options_and_v_scrollbar_w(
            vp,
            1.0,
            1.0,
            EditorPaintOptions::default(),
            Some(14.0),
        );
        assert!(l.v_scrollbar_bounds.is_none());
        assert_eq!(l.text_bounds.width, 76.0);

        // Overflowing buffer, but suppressed: still no column.
        let overflow = make_editor(4, 100, 40);
        let l = overflow.layout_with_options_and_v_scrollbar_w(
            vp,
            1.0,
            1.0,
            EditorPaintOptions {
                suppress_v_scrollbar: true,
                ..Default::default()
            },
            Some(14.0),
        );
        assert!(l.v_scrollbar_bounds.is_none());
        assert_eq!(l.text_bounds.width, 76.0);
    }

    /// `right_reserve_w` narrows the text area and the horizontal
    /// scrollbar by exactly the reserve, while the vertical scrollbar
    /// stays pinned to the viewport's true right edge — the `text |
    /// reserved strip | scrollbar` layout a minimap-beside-editor host
    /// needs. `right_reserve_w: 0.0` must reproduce
    /// `layout_with_options_and_v_scrollbar_w` exactly.
    #[test]
    fn editor_layout_reserve_narrows_text_keeps_scrollbar_flush() {
        let ed = make_editor(4, 100, 40);
        let vp = Rect::new(0.0, 0.0, 80.0, 24.0);

        let zero_reserve = ed.layout_with_options_and_reserve(
            vp,
            1.0,
            1.0,
            EditorPaintOptions::default(),
            Some(14.0),
            0.0,
        );
        let baseline = ed.layout_with_options_and_v_scrollbar_w(
            vp,
            1.0,
            1.0,
            EditorPaintOptions::default(),
            Some(14.0),
        );
        assert_eq!(zero_reserve.text_bounds, baseline.text_bounds);
        assert_eq!(zero_reserve.v_scrollbar_bounds, baseline.v_scrollbar_bounds);

        let l = ed.layout_with_options_and_reserve(
            vp,
            1.0,
            1.0,
            EditorPaintOptions::default(),
            Some(14.0),
            10.0,
        );
        // gutter 4 + v_scrollbar 14 + reserve 10 = 28 consumed; text gets 52.
        assert_eq!(l.text_bounds.width, 80.0 - 4.0 - 14.0 - 10.0);
        let vsb = l.v_scrollbar_bounds.expect("buffer overflows the viewport");
        // Scrollbar stays flush with the viewport's true right edge,
        // unaffected by the reserve.
        assert_eq!(vsb.x, vp.x + vp.width - 14.0);
        assert_eq!(vsb.width, 14.0);
        // The reserved strip is the gap between text_bounds and the
        // scrollbar: [text_bounds right edge, v_scrollbar left edge).
        let reserved_strip_w = vsb.x - (l.text_bounds.x + l.text_bounds.width);
        assert_eq!(reserved_strip_w, 10.0);
    }

    /// A negative `right_reserve_w` must clamp to `0.0` rather than
    /// growing the text area or panicking on an unsigned-looking
    /// subtraction.
    #[test]
    fn editor_layout_reserve_negative_clamps_to_zero() {
        let ed = make_editor(4, 10, 20);
        let vp = Rect::new(0.0, 0.0, 80.0, 24.0);
        let l = ed.layout_with_options_and_reserve(
            vp,
            1.0,
            1.0,
            EditorPaintOptions::default(),
            None,
            -10.0,
        );
        assert_eq!(l.text_bounds.width, 76.0);
    }

    /// When the reserve consumes the whole viewport (beyond what's left
    /// after the gutter and a would-be scrollbar column), the vertical
    /// scrollbar must be dropped rather than given negative width.
    #[test]
    fn editor_layout_reserve_suppresses_scrollbar_when_viewport_too_narrow() {
        let ed = make_editor(4, 100, 40);
        let vp = Rect::new(0.0, 0.0, 80.0, 24.0);
        let l = ed.layout_with_options_and_reserve(
            vp,
            1.0,
            1.0,
            EditorPaintOptions::default(),
            None,
            76.0,
        );
        assert!(l.v_scrollbar_bounds.is_none());
        assert_eq!(l.text_bounds.width, 0.0);
    }

    #[test]
    fn editor_layout_no_scrollbar_when_content_fits() {
        let ed = make_editor(4, 10, 20);
        let vp = Rect::new(0.0, 0.0, 80.0, 24.0);
        let l = ed.layout(vp, 1.0, 1.0);
        assert!(l.v_scrollbar_bounds.is_none());
        assert!(l.h_scrollbar_bounds.is_none());
        // Text gets full width minus gutter.
        assert_eq!(l.text_bounds.width, 76.0);
    }

    #[test]
    fn editor_layout_h_scrollbar_present() {
        let ed = make_editor(4, 10, 200);
        let vp = Rect::new(0.0, 0.0, 80.0, 24.0);
        let l = ed.layout(vp, 1.0, 1.0);
        assert!(l.h_scrollbar_bounds.is_some());
        let hsb = l.h_scrollbar_bounds.unwrap();
        assert_eq!(hsb.y, 23.0); // bottom row
        assert_eq!(hsb.height, 1.0);
    }

    #[test]
    fn editor_hit_test_text_area() {
        let mut ed = make_editor(4, 100, 40);
        ed.scroll_top = 10;
        ed.scroll_left = 5;
        let vp = Rect::new(0.0, 0.0, 80.0, 24.0);
        let l = ed.layout(vp, 1.0, 1.0);
        // Click at text_bounds origin → line=scroll_top, col=scroll_left.
        assert_eq!(
            l.hit_test(4.0, 0.0),
            EditorHit::BufferPos { line: 10, col: 5 }
        );
        // Click 3 cols in, 2 rows down.
        assert_eq!(
            l.hit_test(7.0, 2.0),
            EditorHit::BufferPos { line: 12, col: 8 }
        );
    }

    #[test]
    fn editor_hit_test_gutter() {
        let mut ed = make_editor(4, 100, 40);
        ed.scroll_top = 5;
        let vp = Rect::new(0.0, 0.0, 80.0, 24.0);
        let l = ed.layout(vp, 1.0, 1.0);
        assert_eq!(
            l.hit_test(1.0, 3.0),
            EditorHit::Gutter {
                line_idx: 8,
                gutter_col: 1
            }
        );
    }

    #[test]
    fn editor_hit_test_v_scrollbar() {
        let ed = make_editor(4, 100, 40);
        let vp = Rect::new(0.0, 0.0, 80.0, 24.0);
        let l = ed.layout(vp, 1.0, 1.0);
        assert_eq!(l.hit_test(79.0, 5.0), EditorHit::VScrollbar);
    }

    #[test]
    fn editor_hit_test_h_scrollbar() {
        let ed = make_editor(4, 10, 200);
        let vp = Rect::new(0.0, 0.0, 80.0, 24.0);
        let l = ed.layout(vp, 1.0, 1.0);
        assert_eq!(l.hit_test(10.0, 23.0), EditorHit::HScrollbar);
    }

    #[test]
    fn editor_hit_test_outside() {
        let ed = make_editor(4, 100, 40);
        let vp = Rect::new(10.0, 10.0, 80.0, 24.0);
        let l = ed.layout(vp, 1.0, 1.0);
        assert_eq!(l.hit_test(5.0, 5.0), EditorHit::Empty);
    }

    #[test]
    fn editor_layout_pixel_units() {
        let ed = make_editor(4, 500, 200);
        let vp = Rect::new(0.0, 0.0, 800.0, 600.0);
        let l = ed.layout(vp, 8.0, 16.0);
        // Gutter: 4 * 8 = 32px.
        let g = l.gutter_bounds.unwrap();
        assert_eq!(g.width, 32.0);
        // V-scrollbar: 8px wide (one cell_width).
        let vsb = l.v_scrollbar_bounds.unwrap();
        assert_eq!(vsb.width, 8.0);
        // Text area: 800 - 32 - 8 = 760px.
        assert_eq!(l.text_bounds.width, 760.0);
        // visible_cols = 760 / 8 = 95
        assert_eq!(l.visible_cols, 95);
        // visible_lines with h_scrollbar: (600 - 16) / 16 = 36
        assert_eq!(l.visible_lines, 36);
    }

    // ── EditorLayout::col_at_x ──────────────────────────────────────

    fn line_with_segment_offset(segment_col_offset: usize) -> EditorLine {
        EditorLine {
            raw_text: "wrapped segment text".into(),
            gutter_text: String::new(),
            spans: Vec::new(),
            line_idx: 0,
            is_current_line: false,
            is_fold_header: false,
            folded_line_count: 0,
            git_diff: None,
            diff_status: None,
            diagnostics: Vec::new(),
            spell_errors: Vec::new(),
            is_breakpoint: false,
            is_conditional_bp: false,
            is_dap_current: false,
            is_wrap_continuation: segment_col_offset > 0,
            segment_col_offset,
            annotation: None,
            annotation_runs: Vec::new(),
            ghost_suffix: None,
            is_ghost_continuation: false,
            indent_guides: Vec::new(),
            colorcolumns: Vec::new(),
        }
    }

    #[test]
    fn editor_col_at_x_matches_hit_test_in_monospace_case() {
        // Non-wrapped row (segment_col_offset == 0): col_at_x must agree
        // with hit_test's BufferPos.col exactly, since both use the same
        // uniform cell-division formula.
        let mut ed = make_editor(4, 100, 40);
        ed.scroll_top = 10;
        ed.scroll_left = 5;
        ed.lines = vec![line_with_segment_offset(0)];
        let vp = Rect::new(0.0, 0.0, 80.0, 24.0);
        let l = ed.layout(vp, 1.0, 1.0);

        match l.hit_test(7.0, 2.0) {
            EditorHit::BufferPos { col, .. } => {
                assert_eq!(l.col_at_x(&ed, 2, 7.0, None), col);
            }
            other => panic!("expected BufferPos, got {other:?}"),
        }
    }

    #[test]
    fn editor_col_at_x_adds_segment_col_offset_for_wrapped_rows() {
        // A wrap-continuation row's resolved column must be shifted by
        // its segment_col_offset so it lands at the right buffer column,
        // not the visual column within the wrapped segment.
        let mut ed = make_editor(4, 100, 40);
        ed.lines = vec![line_with_segment_offset(20)];
        let vp = Rect::new(0.0, 0.0, 80.0, 24.0);
        let l = ed.layout(vp, 1.0, 1.0);

        // Click at text_bounds origin (col_offset == 0, scroll_left == 0):
        // resolved column should be exactly the segment offset.
        assert_eq!(l.col_at_x(&ed, 0, l.text_bounds.x, None), 20);
        // 3 cells further right adds 3.
        assert_eq!(l.col_at_x(&ed, 0, l.text_bounds.x + 3.0, None), 23);
    }

    #[test]
    fn editor_col_at_x_out_of_range_row_falls_back_to_scroll_left() {
        let mut ed = make_editor(4, 100, 40);
        ed.scroll_left = 7;
        ed.lines = Vec::new();
        let vp = Rect::new(0.0, 0.0, 80.0, 24.0);
        let l = ed.layout(vp, 1.0, 1.0);
        assert_eq!(l.col_at_x(&ed, 0, l.text_bounds.x, None), 7);
    }

    // ── EditorLayout::x_at_col ──────────────────────────────────────

    #[test]
    fn editor_x_at_col_round_trips_with_col_at_x_in_monospace_case() {
        let mut ed = make_editor(4, 100, 40);
        ed.scroll_top = 10;
        ed.scroll_left = 5;
        ed.lines = vec![line_with_segment_offset(0)];
        let vp = Rect::new(0.0, 0.0, 80.0, 24.0);
        let l = ed.layout(vp, 1.0, 1.0);

        let col = l.col_at_x(&ed, 2, 7.0, None);
        let x = l.x_at_col(&ed, 2, col, None);
        assert_eq!(l.col_at_x(&ed, 2, x, None), col);
    }

    #[test]
    fn editor_x_at_col_subtracts_segment_col_offset_for_wrapped_rows() {
        // Inverse of editor_col_at_x_adds_segment_col_offset_for_wrapped_rows:
        // a column within a wrap-continuation row's segment must resolve
        // back to the same x col_at_x derived it from.
        let mut ed = make_editor(4, 100, 40);
        ed.lines = vec![line_with_segment_offset(20)];
        let vp = Rect::new(0.0, 0.0, 80.0, 24.0);
        let l = ed.layout(vp, 1.0, 1.0);

        assert_eq!(l.x_at_col(&ed, 0, 20, None), l.text_bounds.x);
        assert_eq!(l.x_at_col(&ed, 0, 23, None), l.text_bounds.x + 3.0);
    }

    #[test]
    fn editor_x_at_col_out_of_range_row_falls_back_to_scroll_left() {
        let mut ed = make_editor(4, 100, 40);
        ed.scroll_left = 7;
        ed.lines = Vec::new();
        let vp = Rect::new(0.0, 0.0, 80.0, 24.0);
        let l = ed.layout(vp, 1.0, 1.0);
        assert_eq!(l.x_at_col(&ed, 0, 7, None), l.text_bounds.x);
    }

    #[test]
    fn editor_col_at_x_and_x_at_col_round_trip_over_a_range() {
        // The property the issue asks for directly: col_at_x(x_at_col(c))
        // == c for every valid on-screen column.
        let mut ed = make_editor(4, 100, 40);
        ed.scroll_left = 3;
        ed.lines = vec![line_with_segment_offset(2)];
        let vp = Rect::new(0.0, 0.0, 80.0, 24.0);
        let l = ed.layout(vp, 1.0, 1.0);

        let base = l.scroll_left + 2; // segment_col_offset
        for col in base..base + 20 {
            let x = l.x_at_col(&ed, 0, col, None);
            assert_eq!(
                l.col_at_x(&ed, 0, x, None),
                col,
                "round-trip failed for col {col}"
            );
        }
    }

    // ── Measured columns ────────────────────────────────────────────

    /// A surface whose text advance is `i` 3, `W` 12, anything else 7,
    /// each scaled by its run and one wider when bold.
    struct ProportionalSurface;

    impl crate::PaintSurface for ProportionalSurface {
        fn surface_begin_frame(&mut self, _v: crate::Viewport) {}
        fn surface_end_frame(&mut self) {}
        fn surface_viewport(&self) -> crate::Viewport {
            crate::Viewport::new(0.0, 0.0, 1.0)
        }
        fn surface_line_height(&self) -> f32 {
            16.0
        }
        fn surface_char_width(&self) -> f32 {
            7.0
        }
        fn surface_measure_text(&self, _t: &str) -> (f32, f32) {
            (0.0, 0.0)
        }
        fn surface_fill_rect(&mut self, _r: Rect, _c: Color) {}
        fn surface_fill_rounded_rect(&mut self, _r: Rect, _radius: f32, _c: Color) {}
        fn surface_stroke_rect(&mut self, _r: Rect, _c: Color, _w: f32) {}
        fn surface_draw_text_run(&mut self, _r: Rect, _t: &str, _c: Color) {}
        fn surface_draw_line(&mut self, _f: crate::Point, _t: crate::Point, _c: Color, _w: f32) {}
        fn surface_push_clip(&mut self, _r: Rect) {}
        fn surface_pop_clip(&mut self) {}
        fn surface_draw_image(
            &mut self,
            _r: Rect,
            _i: &crate::Image,
        ) -> crate::backend::ImagePaintResult {
            crate::backend::ImagePaintResult::Unsupported
        }
        fn surface_text_x_at_index(
            &mut self,
            text: &str,
            runs: &[crate::TextRunStyle],
            _role: crate::FontRole,
            byte_idx: usize,
        ) -> f32 {
            crate::paint_surface::styled_prefix_x(text, runs, byte_idx, &mut |seg, run| {
                let (scale, bold) = run.map_or((1.0, false), |r| (r.scale, r.bold));
                seg.chars()
                    .map(|c| match c {
                        'i' => 3.0,
                        'W' => 12.0,
                        _ => 7.0,
                    } * scale
                        + f32::from(u8::from(bold)))
                    .sum()
            })
        }
    }

    fn measured_editor(text: &str, spans: Vec<EditorStyledSpan>) -> (Editor, EditorLayout) {
        let mut ed = make_editor(2, 1, 40);
        ed.scroll_left = 1;
        let mut line = line_with_segment_offset(0);
        line.raw_text = text.into();
        line.spans = spans;
        ed.lines = vec![line];
        let l = ed.layout(Rect::new(10.0, 0.0, 400.0, 40.0), 7.0, 16.0);
        (ed, l)
    }

    #[test]
    fn col_at_x_resolves_the_glyph_the_surface_measured() {
        let span = |start_byte, end_byte, bold, font_scale| EditorStyledSpan {
            start_byte,
            end_byte,
            style: Style {
                fg: Color::rgb(1, 2, 3),
                bg: None,
                bold,
                italic: false,
                font_scale,
            },
        };
        // `iW` bold, `ab` at 2x: lefts 0, 4, 17, 31, 45, 48.
        let (ed, l) = measured_editor(
            "iWabix",
            vec![span(0, 2, true, 1.0), span(2, 4, false, 2.0)],
        );
        let lefts = [0.0, 4.0, 17.0, 31.0, 45.0, 48.0, 55.0];
        let origin = l.text_bounds.x - 7.0;
        for (col, pair) in lefts.windows(2).enumerate() {
            let x = l.x_at_col(&ed, 0, col, Some(&mut ProportionalSurface));
            assert_eq!(x, origin + pair[0], "x of col {col}");
            for into in [0.1, 0.9] {
                let at = origin + pair[0] + (pair[1] - pair[0]) * into;
                assert_eq!(
                    l.col_at_x(&ed, 0, at, Some(&mut ProportionalSurface)),
                    col,
                    "click {into} into col {col}"
                );
            }
        }
        // Past the end, columns continue one cell each.
        let end = origin + 55.0;
        assert_eq!(
            l.col_at_x(&ed, 0, end + 15.0, Some(&mut ProportionalSurface)),
            8
        );
        assert_eq!(
            l.x_at_col(&ed, 0, 8, Some(&mut ProportionalSurface)),
            end + 14.0
        );
        // Left of the text, column 0.
        assert_eq!(
            l.col_at_x(&ed, 0, origin - 5.0, Some(&mut ProportionalSurface)),
            0
        );
    }

    #[test]
    fn col_at_x_without_a_surface_counts_display_cells() {
        // `a` 1 cell, the emoji 2, `e` + combining acute 1, a tab to the
        // next 4-cell stop, `b`.
        let text = "a\u{2705}e\u{301}\tb";
        let (mut ed, _) = measured_editor(text, Vec::new());
        ed.scroll_left = 0;
        ed.tabstop = 4;
        let l = ed.layout(Rect::new(0.0, 0.0, 40.0, 4.0), 1.0, 1.0);
        let under_cell = [0, 1, 1, 2, 4, 4, 4, 4, 5, 6];
        for (cell, &want) in under_cell.iter().enumerate() {
            let x = l.text_bounds.x + cell as f32 + 0.5;
            assert_eq!(l.col_at_x(&ed, 0, x, None), want, "cell {cell}");
        }
        for (col, cell) in [(0, 0.0), (1, 1.0), (2, 3.0), (4, 4.0), (5, 8.0), (6, 9.0)] {
            assert_eq!(
                l.x_at_col(&ed, 0, col, None),
                l.text_bounds.x + cell,
                "col {col}"
            );
        }
    }

    // ── `EditorSelection::cols_on` ──────────────────────────────────────

    /// Builds a minimal [`EditorLine`] for `cols_on` tests, varying only
    /// the fields that drive its column math.
    fn cols_line(
        line_idx: usize,
        raw_text: &str,
        segment_col_offset: usize,
        is_ghost_continuation: bool,
        diff_status: Option<DiffLine>,
    ) -> EditorLine {
        EditorLine {
            raw_text: raw_text.into(),
            gutter_text: String::new(),
            spans: Vec::new(),
            line_idx,
            is_current_line: false,
            is_fold_header: false,
            folded_line_count: 0,
            git_diff: None,
            diff_status,
            diagnostics: Vec::new(),
            spell_errors: Vec::new(),
            is_breakpoint: false,
            is_conditional_bp: false,
            is_dap_current: false,
            is_wrap_continuation: segment_col_offset > 0,
            segment_col_offset,
            annotation: None,
            annotation_runs: Vec::new(),
            ghost_suffix: None,
            is_ghost_continuation,
            indent_guides: Vec::new(),
            colorcolumns: Vec::new(),
        }
    }

    fn plain(line_idx: usize, raw_text: &str) -> EditorLine {
        cols_line(line_idx, raw_text, 0, false, None)
    }

    /// Plain line × Char selection: single-line range is `[start_col,
    /// end_col + 1)`, doesn't extend past its own text.
    #[test]
    fn cols_on_plain_line_char_selection() {
        let line = plain(0, "hello world");
        let sel = EditorSelection {
            kind: SelectionKind::Char,
            start_line: 0,
            start_col: 2,
            end_line: 0,
            end_col: 5,
        };
        let cols = sel.cols_on(&line).expect("line is within selection range");
        assert_eq!((cols.start, cols.end), (2, 6));
        assert!(!cols.extends_beyond);
    }

    /// A line outside `[start_line, end_line]` is not selected at all.
    #[test]
    fn cols_on_returns_none_outside_selection_line_range() {
        let sel = EditorSelection {
            kind: SelectionKind::Char,
            start_line: 3,
            start_col: 0,
            end_line: 5,
            end_col: 0,
        };
        assert_eq!(sel.cols_on(&plain(1, "before")), None);
        assert_eq!(sel.cols_on(&plain(6, "after")), None);
        assert!(sel.cols_on(&plain(4, "inside")).is_some());
    }

    /// A ghost-text continuation row is virtual (no buffer columns) and
    /// must never be selected, even when its `line_idx` falls inside the
    /// selection's buffer-line range (ghost rows repeat the owning
    /// line's `line_idx`).
    #[test]
    fn cols_on_ghost_continuation_row_is_none() {
        let line = cols_line(0, "", 0, true, None);
        let sel = EditorSelection {
            kind: SelectionKind::Line,
            start_line: 0,
            start_col: 0,
            end_line: 0,
            end_col: 0,
        };
        assert_eq!(sel.cols_on(&line), None);
    }

    /// A diff-padding filler row has no buffer content and must never be
    /// selected.
    #[test]
    fn cols_on_diff_padding_row_is_none() {
        let line = cols_line(2, "", 0, false, Some(DiffLine::Padding));
        let sel = EditorSelection {
            kind: SelectionKind::Block,
            start_line: 0,
            start_col: 0,
            end_line: 4,
            end_col: 3,
        };
        assert_eq!(sel.cols_on(&line), None);
    }

    /// Diff statuses other than `Padding` don't suppress selection.
    #[test]
    fn cols_on_diff_added_row_is_still_selectable() {
        let line = cols_line(0, "added line", 0, false, Some(DiffLine::Added));
        let sel = EditorSelection {
            kind: SelectionKind::Char,
            start_line: 0,
            start_col: 0,
            end_line: 0,
            end_col: 2,
        };
        assert_eq!(sel.cols_on(&line).map(|c| (c.start, c.end)), Some((0, 3)));
    }

    /// A wrap-continuation segment's returned columns are already
    /// shifted into segment-local space (subtract nothing further) — a
    /// selection covering buffer columns `[10, 25)` on a row whose
    /// `segment_col_offset` is 10 (this segment's own text spans buffer
    /// columns `[10, 30)`) highlights local columns `[0, 15)`.
    #[test]
    fn cols_on_wrapped_segment_offsets_into_local_columns() {
        let line = cols_line(0, &"x".repeat(20), 10, false, None);
        let sel = EditorSelection {
            kind: SelectionKind::Char,
            start_line: 0,
            start_col: 10,
            end_line: 0,
            end_col: 24,
        };
        let cols = sel.cols_on(&line).expect("segment overlaps selection");
        assert_eq!((cols.start, cols.end), (0, 15));
        assert!(!cols.extends_beyond);
    }

    /// A selection entirely before a wrapped segment's own columns
    /// doesn't touch that segment.
    #[test]
    fn cols_on_wrapped_segment_before_selection_is_none() {
        let line = cols_line(0, &"x".repeat(20), 10, false, None);
        let sel = EditorSelection {
            kind: SelectionKind::Char,
            start_line: 0,
            start_col: 0,
            end_line: 0,
            end_col: 4,
        };
        assert_eq!(sel.cols_on(&line), None);
    }

    /// A multi-line Char selection that continues past this segment's
    /// own text sets `extends_beyond` — the flag pixel-measuring
    /// backends (GTK/macOS) use to extend the highlight to the edge of
    /// the rendered line instead of stopping at the last character.
    #[test]
    fn cols_on_char_selection_spanning_multiple_lines_extends_beyond_last_line() {
        let line = plain(0, "short");
        let sel = EditorSelection {
            kind: SelectionKind::Char,
            start_line: 0,
            start_col: 0,
            end_line: 2,
            end_col: 3,
        };
        let cols = sel.cols_on(&line).expect("first line is in range");
        assert_eq!((cols.start, cols.end), (0, 5));
        assert!(
            cols.extends_beyond,
            "line 0 isn't the selection's last line"
        );
    }

    /// `SelectionKind::Line` always spans the whole row and always sets
    /// `extends_beyond` (a line selection is never bounded by its own
    /// text length).
    #[test]
    fn cols_on_line_kind_always_extends_beyond() {
        let line = plain(1, "abc");
        let sel = EditorSelection {
            kind: SelectionKind::Line,
            start_line: 0,
            start_col: 99, // ignored for Line
            end_line: 2,
            end_col: 99, // ignored for Line
        };
        let cols = sel.cols_on(&line).expect("line 1 is within [0, 2]");
        assert!(cols.extends_beyond);
    }

    /// `SelectionKind::Block` applies the exact same `[start_col,
    /// end_col]` column window to every covered line — unlike `Char`,
    /// it does not widen to the full line on interior rows.
    #[test]
    fn cols_on_block_kind_uses_same_columns_on_every_line() {
        let sel = EditorSelection {
            kind: SelectionKind::Block,
            start_line: 0,
            start_col: 2,
            end_line: 2,
            end_col: 4,
        };
        for idx in 0..=2 {
            let line = plain(idx, "0123456789");
            let cols = sel.cols_on(&line).unwrap();
            assert_eq!((cols.start, cols.end), (2, 5), "line {idx}");
        }
    }

    /// A blank buffer line inside a multi-line Char/Block selection still
    /// gets one highlighted column (vim's convention: a selected empty
    /// line shows a cursor-width highlight rather than nothing).
    #[test]
    fn cols_on_blank_interior_line_highlights_one_column() {
        let line = plain(1, "");
        let sel = EditorSelection {
            kind: SelectionKind::Char,
            start_line: 0,
            start_col: 5,
            end_line: 2,
            end_col: 1,
        };
        let cols = sel.cols_on(&line).expect("blank interior line is selected");
        assert_eq!((cols.start, cols.end), (0, 1));
    }

    // ── `new`/`with_*`/`Default` builders ──────────────────────────────

    /// `Default::default()` matches `Editor::new` with an empty id and a
    /// zero `Rect` — the `new(required…)`/`with_*`/`Default` trio only
    /// differs in what `id`/`rect` it carries.
    #[test]
    fn default_matches_new_with_empty_id_and_rect() {
        assert_eq!(
            Editor::default(),
            Editor::new(WidgetId::new(""), Rect::default())
        );
    }

    /// Chaining every `with_*` builder reaches exactly the values the
    /// exhaustive literal in `tests/source_guards/downstream_struct_literals.rs` sets
    /// field-for-field, without writing a struct literal at all.
    #[test]
    fn with_builders_reach_every_field_a_struct_literal_can_set() {
        let ed = Editor::new(WidgetId::new("editor:0"), Rect::new(0.0, 0.0, 80.0, 24.0))
            .with_cursor(EditorCursor {
                pos: CursorPos {
                    view_line: 0,
                    col: 0,
                },
                shape: CursorShape::Bar,
            })
            .with_is_active(true)
            .with_tabstop(4)
            .with_cursorline(true);

        assert_eq!(
            ed,
            Editor {
                id: WidgetId::new("editor:0"),
                rect: Rect::new(0.0, 0.0, 80.0, 24.0),
                lines: Vec::new(),
                cursor: Some(EditorCursor {
                    pos: CursorPos {
                        view_line: 0,
                        col: 0,
                    },
                    shape: CursorShape::Bar,
                }),
                extra_cursors: Vec::new(),
                selection: None,
                extra_selections: Vec::new(),
                yank_highlight: None,
                scroll_top: 0,
                scroll_left: 0,
                total_lines: 0,
                max_col: 0,
                gutter_char_width: 0,
                is_active: true,
                show_active_bg: false,
                has_git_diff: false,
                has_breakpoints: false,
                diagnostic_gutter: HashMap::new(),
                code_action_lines: HashSet::new(),
                bracket_match_positions: Vec::new(),
                active_indent_col: None,
                tabstop: 4,
                cursorline: true,
                lightbulb_glyph: '!',
                paint_options: Default::default(),
            }
        );
    }
}
