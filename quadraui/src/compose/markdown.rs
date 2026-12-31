//! Markdown → [`StyledText`] adapter.
//!
//! Converts a subset of CommonMark to [`StyledText`] lines that the TUI and
//! GTK backends can render.  Supported features:
//!
//! | Syntax | Output |
//! |--------|--------|
//! | `# H1` / `## H2` / `### H3` | bold span + `line_scales[i]` = 2.0 / 1.5 / 1.2 |
//! | `**text**` / `__text__` | [`StyledSpan`] with `bold: true` |
//! | `*text*` / `_text_` | [`StyledSpan`] with `italic: true` |
//! | `` `text` `` | [`StyledSpan`] coloured with [`Theme::accent_fg`] |
//! | `- item` / `* item` (nested, 2 spaces per level) | indent + level-cycled marker (`•` / `◦` / `▪`) span in [`Theme::accent_fg`] |
//! | `1. item` (nested, 2 spaces per level) | indent + `N.` marker span in [`Theme::accent_fg`] |
//! | `` ```lang … ``` `` | `lang` dim header + per-line `┃` code rail; the `` ``` `` fences are **not** shown; `code_blocks` side-channel populated |
//! | `[text](url)` | underlined [`Theme::link_fg`] span; `links` side-channel populated |
//! | `> text` | `│ ` rule in [`Theme::link_fg`] + parsed inline content |
//! | `` \| a \| b \| `` header + `` \|---\|---\| `` separator | aligned columns bordered with `│`/`─`/`┼`, bold header row; `tables` side-channel populated. A row whose separator doesn't parse, or whose column count disagrees with the header, is left as plain text. |
//!
//! Emphasis (`*`/`_`) honours a CommonMark-style **flanking** rule, so
//! `snake_case` identifiers and whitespace-flanked operators are *not*
//! mistaken for emphasis (`foo_bar` and `a * b * c` render upright).  See
//! [`can_open`] / [`can_close`].
//!
//! A runnable demo lives in `examples/tui_markdown.rs` /
//! `examples/gtk_markdown.rs` — it renders a document through
//! [`render_markdown_to_styled`] into a `RichTextPopup`.
//!
//! # Intentional deferrals
//!
//! The following are **consciously out of scope** and tracked in a follow-up
//! issue:
//!
//! * **Images** — TUI has no raster path; lowest priority.
//! * **Link text emphasis** — inline bold/italic inside `[text](url)` is not
//!   parsed; the link text renders as a single unstyled-then-underlined span.
//! * **Escaped `|` inside a table cell** — a cell is split on every literal
//!   `|`; a backslash-escaped pipe is not honoured.
//!
//! # Side-channels
//!
//! [`RenderedMarkdown`] carries additive side-channels that **do not affect
//! the length-aligned vectors** (`lines` / `line_text` / `line_scales`):
//!
//! * `code_blocks: Vec<CodeBlockRange>` — fenced code block extents.
//!   Tree-sitter-capable callers opt into per-language highlighting using this.
//! * `links: Vec<(usize, Range<usize>, String)>` — `(line_idx, byte_range,
//!   url)` triples.  `byte_range` indexes into `line_text[line_idx]`.
//! * `tables: Vec<Range<usize>>` — one entry per table block, the line-index
//!   range (header through its last body row, inclusive of the separator
//!   row) it occupies.  [`wrap_rendered_markdown`] never word-wraps a line
//!   inside one of these ranges, the same treatment fenced code gets.
//!
//! # Re-wrapping without re-parsing
//!
//! [`render_markdown_to_styled_wrapped`] parses `input` and wraps it in one
//! call. A caller that re-wraps the same document repeatedly — e.g. a widget
//! re-flowing its already-parsed content on every resize — calls
//! [`wrap_rendered_markdown`] directly on the [`RenderedMarkdown`] it already
//! has, skipping the parse. [`markdown_rows`] wraps the same way but returns
//! one [`MarkdownRow`] per visual row instead of three parallel vectors, for
//! a caller building a row list to paint (the TUI and GTK `Markdown` widgets
//! both use it, so neither writes its own wrap loop).
//!
//! # Example
//!
//! ```rust
//! # use quadraui::compose::markdown::render_markdown_to_styled;
//! # use quadraui::Theme;
//! let md = "# Hello\n**bold** and *italic* and `code`";
//! let result = render_markdown_to_styled(md, &Theme::default());
//! assert_eq!(result.lines.len(), result.line_scales.len());
//! assert!(result.line_scales[0] > 1.0); // heading
//! ```

use std::collections::HashSet;
use std::ops::Range;

use crate::text_util::{char_cell_width, display_width, wrap_spans_with, WrapPolicy};
use crate::theme::Theme;
use crate::types::{StyledSpan, StyledText};

// ── Public output types ────────────────────────────────────────────────────

/// A fenced code block encountered during rendering.
///
/// `fence_open` is the index (into `RenderedMarkdown::lines`) of the opening
/// `` ``` `` fence line.  Content lines span indices
/// `fence_open + 1 .. fence_close` (exclusive).  If the input ended without a
/// closing fence, `fence_close` is `None`.
#[derive(Debug, Clone)]
pub struct CodeBlockRange {
    /// Line index of the opening `` ``` `` fence.
    pub fence_open: usize,
    /// Line index of the closing `` ``` `` fence, or `None` when unclosed.
    pub fence_close: Option<usize>,
    /// Language hint from the opening fence (e.g. `"rust"`, `"python"`).
    pub lang: Option<String>,
}

/// Output of [`render_markdown_to_styled`].
///
/// All three primary `Vec`s are **always the same length** — one entry per
/// rendered line.  The invariant holds for all inputs including empty strings
/// and inputs that contain fenced code blocks.
///
/// `code_blocks` and `links` are **additive side-channels**: their lengths are
/// independent of the primary vectors.  Consumers that only need styled text
/// can ignore them.
#[derive(Debug, Clone, Default)]
pub struct RenderedMarkdown {
    /// One [`StyledText`] per line, with inline formatting applied.
    pub lines: Vec<StyledText>,
    /// Plain text of each line (all span text concatenated, markdown syntax
    /// stripped).  Useful for hit-tests, search, and accessibility.
    pub line_text: Vec<String>,
    /// Per-line font-scale factor.  `1.0` for body text; `2.0` / `1.5` /
    /// `1.2` for H1 / H2 / H3 respectively.
    pub line_scales: Vec<f32>,
    /// Fenced code blocks.  Each entry describes the opening and closing fence
    /// line indices plus the optional language tag.  Additive — does not affect
    /// the primary vector lengths.
    pub code_blocks: Vec<CodeBlockRange>,
    /// Links found in the input.  Each entry is `(line_idx, byte_range, url)`.
    /// `line_idx` indexes into the primary vectors.  `byte_range` is a byte
    /// range into `line_text[line_idx]`.  Additive.
    pub links: Vec<(usize, Range<usize>, String)>,
    /// Pipe-table blocks.  Each entry is the inclusive line-index range
    /// (header row through the last body row) one table occupies.
    /// Additive — does not affect the primary vector lengths.
    pub tables: Vec<Range<usize>>,
}

// ── Internal types ─────────────────────────────────────────────────────────

/// A link extracted during inline parsing.
///
/// `plain_offset` is the byte offset of the link text in the assembled
/// `inner_plain` string (the concatenation of all span texts returned by
/// `parse_inline`).  It is recorded *inside* `parse_inline` as spans are
/// built — not reconstructed by searching afterward — so duplicate link
/// texts that also appear as plain text before the link always resolve to
/// the correct position.
struct RawLink {
    text: String,
    url: String,
    /// Byte offset of `text` within the `inner_plain` produced by the same
    /// `parse_inline` call that created this link.
    plain_offset: usize,
}

// ── Public entry point ─────────────────────────────────────────────────────

/// Convert a markdown `input` string to [`RenderedMarkdown`] using `theme`
/// for colours.
///
/// Each `\n`-separated line in `input` produces exactly one entry in all
/// three primary output vectors (`lines`, `line_text`, `line_scales`).  The
/// function is deterministic and allocation-light (no regex, no external
/// parser crate — pure Rust string scanning).
///
/// Fenced code blocks span multiple raw lines.  All fence and content lines
/// are included in the primary vectors (one entry per raw line), but no
/// inner emphasis is parsed for code block content.
pub fn render_markdown_to_styled(input: &str, theme: &Theme) -> RenderedMarkdown {
    let mut result = RenderedMarkdown::default();
    let mut in_code_block = false;
    let mut open_fence_idx: Option<usize> = None;
    let mut open_fence_lang: Option<String> = None;

    let raw_lines: Vec<&str> = input.lines().collect();
    let mut i = 0usize;
    while i < raw_lines.len() {
        let raw_line = raw_lines[i];
        let line_idx = result.lines.len();

        if in_code_block {
            // Inside a fenced code block — check for closing fence first.
            if detect_fence(raw_line).is_some() {
                // Closing fence — rendered as a blank row (the ``` delimiter
                // is never shown; the code rail above already delimits the
                // block).
                result.code_blocks.push(CodeBlockRange {
                    fence_open: open_fence_idx.unwrap_or(line_idx),
                    fence_close: Some(line_idx),
                    lang: open_fence_lang.take(),
                });
                let (plain, styled) = render_fence_close();
                result.lines.push(styled);
                result.line_text.push(plain);
                result.line_scales.push(1.0);
                in_code_block = false;
                open_fence_idx = None;
            } else {
                // Code block content — no emphasis parsing.
                let (plain, styled) = render_code_content(raw_line, theme);
                result.lines.push(styled);
                result.line_text.push(plain);
                result.line_scales.push(1.0);
            }
            i += 1;
        } else if let Some(lang) = detect_fence(raw_line) {
            // Opening fence — rendered as a dim language header (or a blank
            // row when untagged).  The ``` delimiter is never shown.
            let (plain, styled) = render_fence_open(lang.as_deref(), theme);
            result.lines.push(styled);
            result.line_text.push(plain);
            result.line_scales.push(1.0);
            in_code_block = true;
            open_fence_idx = Some(line_idx);
            open_fence_lang = lang;
            i += 1;
        } else {
            let table_len = if line_is_other_block_prefix(raw_line) {
                None
            } else {
                detect_table_block(&raw_lines[i..])
            };
            match table_len {
                Some(consumed) => {
                    // A pipe-table header + separator (+ optional body
                    // rows). Render the whole block as one unit so column
                    // widths line up across every row.
                    let table_start = line_idx;
                    render_table_block(&raw_lines[i..i + consumed], theme, &mut result);
                    result.tables.push(table_start..table_start + consumed);
                    i += consumed;
                }
                None => {
                    // Regular line — headings, lists, blockquotes, body,
                    // inline markup.
                    let (plain, styled, scale, line_links) = render_regular_line(raw_line, theme);
                    for (start, end, url) in line_links {
                        result.links.push((line_idx, start..end, url));
                    }
                    result.lines.push(styled);
                    result.line_text.push(plain);
                    result.line_scales.push(scale);
                    i += 1;
                }
            }
        }
    }

    // An unclosed code block: record it with no closing fence.
    if in_code_block {
        if let Some(fence_open) = open_fence_idx {
            result.code_blocks.push(CodeBlockRange {
                fence_open,
                fence_close: None,
                lang: open_fence_lang,
            });
        }
    }

    result
}

// ── Width-aware wrapped rendering ─────────────────────────────────────────

/// Convert a markdown `input` string to [`RenderedMarkdown`] with word-wrap
/// applied to body content so that all visual rows fit within `width`
/// characters.
///
/// # Behaviour
///
/// - Each non-code body line is wrapped at word boundaries (the last space
///   that falls within the first `width` characters).  A token longer than
///   `width` is **hard-split** at exactly `width` characters rather than
///   overflowing.
/// - **Fenced code blocks are never wrapped.**  The opening fence (language
///   header), every content line, and the closing fence are copied verbatim.
///   The [`RenderedMarkdown::code_blocks`] side-channel indices are remapped
///   to the new line positions so consumers remain correct.
/// - Per-span styling (fg, bg, bold, italic, underline) is preserved when a
///   span is split across a wrap boundary: both halves carry the original
///   style flags.
/// - The [`RenderedMarkdown::links`] side-channel is remapped onto the
///   output row (and local byte range within that row's plain text) that
///   still holds each link's text, so URL hit-testing stays correct after
///   wrapping.
/// - `width == 0` delegates to [`render_markdown_to_styled`] unchanged.
/// - Empty input produces empty output vectors (no-op).
///
/// # All-vectors-aligned invariant
///
/// `lines`, `line_text`, and `line_scales` are always the same length — one
/// entry per visual row, including wrapped continuation rows.
pub fn render_markdown_to_styled_wrapped(
    input: &str,
    theme: &Theme,
    width: usize,
) -> RenderedMarkdown {
    wrap_rendered_markdown(&render_markdown_to_styled(input, theme), theme, width)
}

/// Word-wrap an already-[`render_markdown_to_styled`]'d document to `width`
/// display cells, without re-parsing `base`'s markdown source.
///
/// This is the wrapping half of [`render_markdown_to_styled_wrapped`],
/// extracted so a caller holding a [`RenderedMarkdown`] it already parsed —
/// a widget re-flowing on resize, say — re-wraps it directly instead of
/// parsing the source string again. [`render_markdown_to_styled_wrapped`]
/// is exactly `wrap_rendered_markdown(&render_markdown_to_styled(input,
/// theme), theme, width)`; both entry points therefore run the one wrap
/// implementation below.
///
/// # Behaviour
///
/// - Each non-code, non-table body line is wrapped at word boundaries (the
///   last space that falls within the first `width` characters).  A token
///   longer than `width` is **hard-split** at exactly `width` characters
///   rather than overflowing.
/// - **Fenced code blocks and table blocks are never wrapped.**  Every line
///   belonging to one is copied verbatim; the
///   [`RenderedMarkdown::code_blocks`] and [`RenderedMarkdown::tables`]
///   side-channel indices are remapped to the new line positions so
///   consumers remain correct.
/// - Per-span styling (fg, bg, bold, italic, underline) is preserved when a
///   span is split across a wrap boundary: both halves carry the original
///   style flags.
/// - The [`RenderedMarkdown::links`] side-channel is remapped onto the
///   output row (and local byte range within that row's plain text) that
///   still holds each link's text, so URL hit-testing stays correct after
///   wrapping.
/// - `width == 0` returns `base` unchanged (no-op).
/// - Empty input produces empty output vectors (no-op).
///
/// # All-vectors-aligned invariant
///
/// `lines`, `line_text`, and `line_scales` are always the same length — one
/// entry per visual row, including wrapped continuation rows.
pub fn wrap_rendered_markdown(
    base: &RenderedMarkdown,
    theme: &Theme,
    width: usize,
) -> RenderedMarkdown {
    if width == 0 || base.lines.is_empty() {
        return base.clone();
    }
    wrap_rendered_markdown_generic(
        base,
        theme,
        &|c, _bold| char_cell_width(c) as usize,
        &|_scale| width,
        false,
    )
}

/// [`wrap_rendered_markdown`], generalised from a fixed display-cell
/// budget to `max_width` real pixels, measured through `width_of` — the
/// caller's own font/weight advance per character (the role a pixel
/// backend paints body text in; code and table lines are never wrapped
/// either way, so their editor-font width never needs measuring here).
///
/// A line's own [`RenderedMarkdown::line_scales`] factor already
/// multiplies its glyphs' real size on a pixel grid, so this wraps that
/// line against `max_width / scale` in `width_of`'s own (unscaled) units
/// rather than `max_width` directly — the row's glyphs, painted at
/// `scale`, still land inside `max_width` once scaled up. A heading
/// therefore wraps at its own, larger scale instead of staying one row
/// regardless of length, unlike [`wrap_rendered_markdown`]'s cell-grid
/// caller, where `scale` never changes a terminal cell's size.
///
/// A wrapped list item (bulleted or numbered) also re-indents every
/// continuation row to the column its content starts at — blank padding
/// the width of its marker, not the marker glyph repeated — the same
/// treatment [`wrap_rendered_markdown_generic`] already gives a wrapped
/// blockquote's bar. [`wrap_rendered_markdown`] does not: a terminal's
/// cell-grid story for this widget predates this behaviour and the issue
/// introducing it scopes the change to the pixel grid only.
///
/// A wrapped heading's continuation rows paint at the heading's own
/// [`RenderedMarkdown::line_scales`] factor too, not body scale: on a
/// pixel grid that factor is the row's real glyph size
/// ([`crate::primitives::message_list::MessageList::layout_scaled`]), so
/// a body-scale continuation row would paint its glyphs at half the
/// heading's size and leave most of its own row height empty.
/// [`wrap_rendered_markdown`]'s cell-grid caller keeps every continuation
/// row at `1.0` regardless — a terminal cell's size never changes with
/// `scale`, so there is nothing to fix there.
///
/// `width_of`'s second argument is the character's owning span's
/// [`StyledSpan::bold`]; every heading span and any `**bold**` run is
/// `bold: true`, so a caller whose `width_of` measures a bold run wider
/// than regular weight wraps it before it would overflow `max_width`.
///
/// `max_width <= 0.0` (or non-finite) returns `base` unchanged, the same
/// no-op convention as [`wrap_rendered_markdown`]'s `width == 0`.
pub fn wrap_rendered_markdown_px(
    base: &RenderedMarkdown,
    theme: &Theme,
    max_width: f32,
    width_of: &dyn Fn(char, bool) -> f32,
) -> RenderedMarkdown {
    // Fixed-point scale so the shared integer wrap core
    // ([`wrap_chars_by_width`]/[`wrap_chars_by_word`]) keeps sub-pixel
    // precision instead of rounding every glyph to a whole pixel before
    // deciding where to break.
    const SCALE: f32 = 64.0;
    if !max_width.is_finite() || max_width <= 0.0 || base.lines.is_empty() {
        return base.clone();
    }
    let fixed_width_of =
        |c: char, bold: bool| -> usize { (width_of(c, bold).max(0.0) * SCALE).round() as usize };
    wrap_rendered_markdown_generic(
        base,
        theme,
        &fixed_width_of,
        &|scale| {
            let scale = if scale.is_finite() && scale > 0.0 {
                scale
            } else {
                1.0
            };
            ((max_width / scale).max(0.0) * SCALE).round() as usize
        },
        true,
    )
}

/// Shared core of [`wrap_rendered_markdown`] and
/// [`wrap_rendered_markdown_px`]: word-wraps every non-code, non-table
/// line of `base`, measuring a character's width through `width_of`
/// (char plus its owning span's `bold`) and a line's own wrap budget
/// through `budget_for_scale(line_scales[i])` — both in the same,
/// caller-chosen unit space (display cells for the cell-grid caller,
/// fixed-point pixels for the pixel-grid one; neither this function nor
/// its callers ever mixes the two). `reindent_lists` additionally
/// re-indents a wrapped list item's continuation rows (see
/// [`wrap_rendered_markdown_px`]'s own doc) and gives a continuation row
/// its line's own scale instead of body scale `1.0` — both pixel-grid-only
/// behaviours; the cell-grid caller passes `false` to keep its output
/// unchanged.
///
/// # Behaviour
///
/// - Each non-code, non-table body line is wrapped at word boundaries (the
///   last space that still fits the line's own budget). A token wider than
///   the budget is **hard-split** rather than overflowing.
/// - **Fenced code blocks and table blocks are never wrapped.** Every line
///   belonging to one is copied verbatim; the
///   [`RenderedMarkdown::code_blocks`] and [`RenderedMarkdown::tables`]
///   side-channel indices are remapped to the new line positions so
///   consumers remain correct.
/// - Per-span styling (fg, bg, bold, italic, underline) is preserved when a
///   span is split across a wrap boundary: both halves carry the original
///   style flags.
/// - The [`RenderedMarkdown::links`] side-channel is remapped onto the
///   output row (and local byte range within that row's plain text) that
///   still holds each link's text, so URL hit-testing stays correct after
///   wrapping.
///
/// # All-vectors-aligned invariant
///
/// `lines`, `line_text`, and `line_scales` are always the same length — one
/// entry per visual row, including wrapped continuation rows.
fn wrap_rendered_markdown_generic(
    base: &RenderedMarkdown,
    theme: &Theme,
    width_of: &dyn Fn(char, bool) -> usize,
    budget_for_scale: &dyn Fn(f32) -> usize,
    reindent_lists: bool,
) -> RenderedMarkdown {
    // Build the set of line indices that must NOT be word-wrapped: every
    // line belonging to a fenced code block or a table block is exempt.
    let mut no_wrap: HashSet<usize> = HashSet::new();
    for cb in &base.code_blocks {
        // For unclosed blocks, protect from fence_open to the last line.
        let close = cb
            .fence_close
            .unwrap_or_else(|| base.lines.len().saturating_sub(1));
        for i in cb.fence_open..=close {
            no_wrap.insert(i);
        }
    }
    for table in &base.tables {
        no_wrap.extend(table.clone());
    }

    let mut out = RenderedMarkdown::default();
    // For each original line index, record the index of its first output
    // line.  Used below to remap code_blocks/tables indices.
    let mut orig_to_out_start: Vec<usize> = Vec::with_capacity(base.lines.len());

    for i in 0..base.lines.len() {
        let styled = &base.lines[i];
        let plain = &base.line_text[i];
        let scale = base.line_scales[i];
        let budget = budget_for_scale(scale);

        orig_to_out_start.push(out.lines.len());

        // A blockquote line's plain text always starts with │ (U+2502).  When
        // wrapping produces continuation rows we must re-prepend the prefix so
        // every visual row carries the bar glyph, as required by the acceptance
        // criteria.
        let is_blockquote = plain.starts_with('\u{2502}');
        // A rendered bulleted/numbered list row's own indent+marker prefix
        // byte length, when `reindent_lists` opted in — `None` otherwise, so
        // a cell-grid caller's continuation rows stay exactly as before.
        let list_prefix_len = if reindent_lists {
            rendered_list_item_prefix_len(plain)
        } else {
            None
        };

        // Rows this original line produced, as `(output_row_idx,
        // original_byte_range_covered, extra_prefix_bytes, char_map)`.
        // Used below to remap `links` onto the row (and local byte offset
        // within that row's own plain text) that still holds the link's
        // text after wrapping. `char_map` is
        // [`align_wrapped_segment`]'s `(original_byte, row_byte)` table for
        // a wrapped row, `None` for a row copied verbatim.
        let mut rows_for_line: Vec<(usize, Range<usize>, usize, Option<CharMap>)> = Vec::new();

        // Measured per span (not per `plain` char with a blanket `bold:
        // false`) so a heading or a `**bold**` run's real, wider advance
        // decides whether the line needs to wrap at all, matching the
        // per-span measurement `wrap_spans_with` uses once it does.
        let line_width: usize = styled
            .spans
            .iter()
            .flat_map(|s| s.text.chars().map(move |c| (c, s.bold)))
            .map(|(c, bold)| width_of(c, bold))
            .sum();
        if no_wrap.contains(&i) || line_width <= budget {
            // No wrapping needed: copy the line as-is.
            rows_for_line.push((out.lines.len(), 0..plain.len(), 0, None));
            out.lines.push(styled.clone());
            out.line_text.push(plain.clone());
            out.line_scales.push(scale);
        } else {
            // Wrap this line into one or more visual rows. `wrap_spans_with`
            // operates directly on the styled spans (width-aware,
            // word-boundary aware) and hands back each row already split
            // into styled chunks — no separate char-offset pass needed.
            let groups = wrap_spans_with(&styled.spans, budget, WrapPolicy::Word, width_of);
            // Cursor into `plain` for locating each segment's original byte
            // range below — `seg_plain.len()` alone would under-count: a
            // `WrapPolicy::Word` break drops the single whitespace char it
            // broke on, so segments concatenated by length alone drift
            // short of `plain` by one dropped byte per break.
            let mut search_from = 0usize;
            for (seg_idx, group) in groups.into_iter().enumerate() {
                let seg_plain: String = group.iter().map(|s| s.text.as_str()).collect();
                let seg_styled = StyledText { spans: group };
                // Every segment of a cell-grid line keeps body scale 1.0
                // after the first row — a terminal cell never changes size,
                // so `wrap_rendered_markdown`'s own `scale` is always 1.0
                // there anyway. On the pixel grid (`reindent_lists`, this
                // line's only other caller), `scale` is the heading's real
                // glyph-size multiplier, and `line_scales[i]` sets both
                // glyph size and row height for every row
                // (`MessageList::layout_scaled`) — a continuation row at a
                // smaller scale would paint undersized and under-fill the
                // taller row its own wrap budget assumed, so it keeps the
                // line's own scale on every segment instead.
                let seg_scale = if seg_idx == 0 || reindent_lists {
                    scale
                } else {
                    1.0
                };
                // Blockquote continuation rows: re-prepend │ (U+2502 + space)
                // so the bar glyph appears on every visual row, not just the
                // first.  The first row already carries the prefix via the
                // base render output. A list item's continuation rows get
                // blank padding instead — same column, no repeated marker.
                let prefix_len = if seg_idx > 0 && is_blockquote {
                    let bq_prefix = "\u{2502} ";
                    let prefix_span = StyledSpan {
                        text: bq_prefix.to_string(),
                        fg: Some(theme.link_fg),
                        bg: None,
                        bold: false,
                        italic: false,
                        underline: false,
                    };
                    let mut final_spans = vec![prefix_span];
                    final_spans.extend(seg_styled.spans);
                    out.lines.push(StyledText { spans: final_spans });
                    out.line_text.push(format!("{bq_prefix}{seg_plain}"));
                    bq_prefix.len()
                } else if seg_idx > 0 && list_prefix_len.is_some() {
                    let Some(len) = list_prefix_len else {
                        unreachable!("checked by is_some above")
                    };
                    let marker_chars = plain[..len].chars().count();
                    let pad = " ".repeat(marker_chars);
                    let pad_span = StyledSpan::plain(pad.clone());
                    let mut final_spans = vec![pad_span];
                    final_spans.extend(seg_styled.spans);
                    out.lines.push(StyledText { spans: final_spans });
                    out.line_text.push(format!("{pad}{seg_plain}"));
                    pad.len()
                } else if seg_idx == 0 && list_prefix_len.is_some() {
                    // The word-wrap tokenizer drops a leading run of
                    // literal `' '` with no word before it, so group 0
                    // never carries this list row's own nesting indent —
                    // its bullet/number marker survives (it's a
                    // non-space token), but a nested item's indent past
                    // level 0 does not. Re-prepend exactly those bytes so
                    // the first row still nests under its own level.
                    let indent_bytes = plain.len() - plain.trim_start_matches(' ').len();
                    let indent = plain[..indent_bytes].to_string();
                    let indent_span = StyledSpan::plain(indent.clone());
                    let mut final_spans = vec![indent_span];
                    final_spans.extend(seg_styled.spans);
                    out.lines.push(StyledText { spans: final_spans });
                    out.line_text.push(format!("{indent}{seg_plain}"));
                    indent.len()
                } else {
                    out.lines.push(seg_styled);
                    out.line_text.push(seg_plain.clone());
                    0
                };
                out.line_scales.push(seg_scale);
                // Align this segment against `plain` char by char from the
                // cursor rather than by summing lengths or substring search:
                // a dropped boundary space and a mid-row whitespace run
                // collapsed to one space both mean `seg_plain` isn't a
                // verbatim slice of `plain`.
                let (orig_range, map) = align_wrapped_segment(plain, search_from, &seg_plain);
                search_from = orig_range.end;
                rows_for_line.push((out.lines.len() - 1, orig_range, prefix_len, Some(map)));
            }
        }

        // Remap this line's links onto whichever output row still holds
        // their text. A link's start byte picks the row; if wrapping split
        // the link itself across a row boundary, its end is clipped to
        // that row's own content so the remapped range never reads past
        // what the row actually painted.
        for (line_idx, range, url) in &base.links {
            if *line_idx != i {
                continue;
            }
            let Some((out_idx, orig_range, prefix_len, map)) = rows_for_line
                .iter()
                .find(|(_, orig_range, _, _)| orig_range.contains(&range.start))
            else {
                continue;
            };
            let clipped_end = range.end.min(orig_range.end);
            let (local_start, local_end) = match map {
                None => (
                    range.start - orig_range.start,
                    clipped_end - orig_range.start,
                ),
                Some(map) => {
                    let row_len = out.line_text[*out_idx].len() - prefix_len;
                    let start = row_byte_for(map, row_len, range.start);
                    (start, row_byte_for(map, row_len, clipped_end).max(start))
                }
            };
            let (local_start, local_end) = (local_start + prefix_len, local_end + prefix_len);
            out.links
                .push((*out_idx, local_start..local_end, url.clone()));
        }
    }

    // Remap code_blocks and tables to the new output line indices.  Both
    // kinds of line are never wrapped (they are in the no_wrap set), so
    // each maps 1-to-1.
    out.code_blocks = base
        .code_blocks
        .iter()
        .map(|cb| CodeBlockRange {
            fence_open: orig_to_out_start[cb.fence_open],
            fence_close: cb.fence_close.map(|c| orig_to_out_start[c]),
            lang: cb.lang.clone(),
        })
        .collect();
    out.tables = base
        .tables
        .iter()
        .map(|t| orig_to_out_start[t.start]..orig_to_out_start[t.end - 1] + 1)
        .collect();

    // `links` is populated row-by-row above as each original line's output
    // rows are produced.

    out
}

/// The byte length of `plain`'s rendered list-item prefix — the leading
/// indent spaces plus its bullet glyph or `N. ` marker, plus the one
/// space after it, exactly the span(s) [`render_regular_line`] builds
/// for a bulleted or numbered list row — or `None` if `plain` is not a
/// rendered list row.
///
/// Works on already-rendered output (mirroring [`list_indent_level`] and
/// [`bullet_marker`]'s own shapes) rather than raw markdown syntax, the
/// same way [`wrap_rendered_markdown_generic`] detects a blockquote row
/// via its rendered │ prefix instead of re-parsing `> `. A wrapped
/// continuation row uses this to re-indent to the same column as the
/// item's content, without repeating the marker glyph itself.
fn rendered_list_item_prefix_len(plain: &str) -> Option<usize> {
    let after_indent = plain.trim_start_matches(' ');
    let indent_len = plain.len() - after_indent.len();
    // Every rendered list row has at least one nesting level, i.e. at
    // least 2 leading spaces (`"  ".repeat(level + 1)` with `level >= 0`).
    if indent_len < 2 {
        return None;
    }
    let mut chars = after_indent.chars();
    let first = chars.next()?;
    if matches!(first, '\u{2022}' | '\u{25E6}' | '\u{25AA}') {
        return (chars.next() == Some(' ')).then_some(indent_len + first.len_utf8() + 1);
    }
    let digits_len = after_indent
        .chars()
        .take_while(char::is_ascii_digit)
        .count();
    if digits_len > 0 && after_indent[digits_len..].starts_with(". ") {
        return Some(indent_len + digits_len + 2);
    }
    None
}

/// `(original_byte, row_byte)` pairs, ascending — see [`align_wrapped_segment`].
type CharMap = Vec<(usize, usize)>;

/// Aligns one wrapped row's text `seg` against the original line `plain`,
/// starting at byte `from`, and returns the original byte range the row
/// covers plus an ascending `(original_byte, row_byte)` table with one entry
/// per row char that came from `plain`.
///
/// `wrap_spans` drops the whitespace it breaks on and collapses a mid-row
/// whitespace run to one space, so `seg` is `plain` minus some whitespace:
/// a whitespace char in `plain` with no counterpart in `seg` is skipped,
/// anything else pairs one-to-one. Every offset is a char boundary of its
/// own string, so slicing with either side never panics.
fn align_wrapped_segment(plain: &str, from: usize, seg: &str) -> (Range<usize>, CharMap) {
    let mut map = Vec::new();
    let mut orig = plain[from..]
        .char_indices()
        .map(|(o, c)| (from + o, c))
        .peekable();
    let mut start = None;
    let mut end = from;
    for (seg_off, sc) in seg.char_indices() {
        while let Some(&(_, pc)) = orig.peek() {
            if pc != sc && pc.is_whitespace() && !sc.is_whitespace() {
                orig.next();
            } else {
                break;
            }
        }
        if sc.is_whitespace() && !orig.peek().is_some_and(|&(_, pc)| pc.is_whitespace()) {
            // Whitespace the wrap produced with no source char here.
            continue;
        }
        let Some((orig_off, pc)) = orig.next() else {
            break;
        };
        start.get_or_insert(orig_off);
        end = orig_off + pc.len_utf8();
        map.push((orig_off, seg_off));
    }
    (start.unwrap_or(from)..end, map)
}

/// The row byte the original byte `orig` lands on, through an
/// [`align_wrapped_segment`] table: the first row char at or past `orig`,
/// or `row_len` when `orig` is past every char the row holds.
fn row_byte_for(map: &[(usize, usize)], row_len: usize, orig: usize) -> usize {
    map.iter()
        .find(|&&(o, _)| o >= orig)
        .map_or(row_len, |&(_, r)| r)
}

/// One visual row of a wrapped [`RenderedMarkdown`] document, ready for a
/// widget to measure and paint.
///
/// `indent` is always `0.0` today: every indent this renderer adds — a list
/// marker, a blockquote bar — is already baked into `spans` as leading
/// plain-text spans, the same way a non-nested bullet row always has been.
/// The field exists so a host that adds its *own* indent on top (the way
/// [`crate::compose::chat::Chat::transcript_rows`] offsets a turn's body
/// past its role header) has somewhere to put it without a breaking
/// addition to this struct later.
#[derive(Debug, Clone, PartialEq)]
pub struct MarkdownRow {
    /// The row's styled spans, ready to paint left to right.
    pub spans: Vec<StyledSpan>,
    /// Font-scale multiplier (`1.0` = body, `2.0`/`1.5`/`1.2` for a
    /// first-segment H1/H2/H3 row; every wrapped continuation row is body
    /// scale).
    pub scale: f32,
    /// Reserved left-indent offset; always `0.0` — see the struct doc.
    pub indent: f32,
}

/// Word-wrap `rendered` to `width` display cells and return one
/// [`MarkdownRow`] per visual row — the same wrap [`wrap_rendered_markdown`]
/// does, reshaped for a caller building a row list to paint rather than one
/// that wants the three-parallel-vector [`RenderedMarkdown`] shape.
///
/// Both the TUI and GTK `Markdown` widgets call this directly, so neither
/// backend writes its own word-wrap loop.
pub fn markdown_rows(rendered: &RenderedMarkdown, theme: &Theme, width: usize) -> Vec<MarkdownRow> {
    let wrapped = wrap_rendered_markdown(rendered, theme, width);
    wrapped
        .lines
        .into_iter()
        .zip(wrapped.line_scales)
        .map(|(styled, scale)| MarkdownRow {
            spans: styled.spans,
            scale,
            indent: 0.0,
        })
        .collect()
}

// ── Fence detection ────────────────────────────────────────────────────────

/// Detect a fenced code block delimiter (`` ``` `` with optional language tag).
///
/// Returns `Some(lang)` where `lang` is the language string (possibly `None`
/// if the fence has no tag).  Returns `None` if this is not a fence line.
fn detect_fence(line: &str) -> Option<Option<String>> {
    let trimmed = line.trim_start();
    if let Some(after_ticks) = trimmed.strip_prefix("```") {
        let after = after_ticks.trim();
        if after.is_empty() {
            Some(None)
        } else {
            Some(Some(after.to_string()))
        }
    } else {
        None
    }
}

// ── Code block line rendering ──────────────────────────────────────────────

/// Left "code rail" prefix prepended to every code-block content line:
/// 2-space indent + `┃` (U+2503, HEAVY VERTICAL) + space.  Deliberately a
/// *heavy* bar so it reads as distinct from the blockquote rule (`│`,
/// U+2502, light) even in plain-text transcripts that discard span colour.
const CODE_RAIL: &str = "  \u{2503} ";

/// Render the opening fence as a dim language header (e.g. `  rust`), or a
/// blank row when the fence carries no language tag.
///
/// The `` ``` `` delimiter itself is **never** emitted — code blocks read as
/// a block via this header plus the per-line rail from [`render_code_content`],
/// which survives even in plain-text contexts (the chat transcript discards
/// span colour and background, so a textual cue is the only thing that shows).
fn render_fence_open(lang: Option<&str>, theme: &Theme) -> (String, StyledText) {
    match lang {
        Some(lang) if !lang.is_empty() => {
            let plain = format!("  {lang}");
            let styled = StyledText {
                spans: vec![
                    StyledSpan::plain("  "),
                    StyledSpan {
                        text: lang.to_string(),
                        fg: Some(theme.muted_fg),
                        bg: None,
                        bold: false,
                        italic: true,
                        underline: false,
                    },
                ],
            };
            (plain, styled)
        }
        _ => blank_line(),
    }
}

/// Render the closing fence as a blank row — the `` ``` `` delimiter is never
/// shown; the rail above already delimits the block.
fn render_fence_close() -> (String, StyledText) {
    blank_line()
}

/// An empty rendered line (no spans, empty plain text).
fn blank_line() -> (String, StyledText) {
    (String::new(), StyledText { spans: Vec::new() })
}

/// Render one content line inside a fenced code block, prefixed with the
/// [`CODE_RAIL`] gutter.
///
/// No emphasis parsing is done.  The rail uses [`Theme::muted_fg`]; the code
/// text uses [`Theme::foreground`].  Both carry a [`Theme::surface_bg`] tint
/// so styling-aware backends paint a contiguous dimmed block; plain-text
/// consumers fall back to the rail glyph as the block cue.
fn render_code_content(line: &str, theme: &Theme) -> (String, StyledText) {
    let plain = format!("{CODE_RAIL}{line}");
    let spans = vec![
        StyledSpan::plain("  "),
        StyledSpan {
            text: "\u{2503} ".to_string(),
            fg: Some(theme.muted_fg),
            bg: Some(theme.surface_bg),
            bold: false,
            italic: false,
            underline: false,
        },
        StyledSpan {
            text: line.to_string(),
            fg: Some(theme.foreground),
            bg: Some(theme.surface_bg),
            bold: false,
            italic: false,
            underline: false,
        },
    ];
    (plain, StyledText { spans })
}

// ── Per-line rendering (regular lines) ────────────────────────────────────

/// Process one regular (non-code-block) markdown line.
///
/// Returns `(plain_text, StyledText, scale, link_entries)`.
/// `link_entries` are `(byte_start, byte_end, url)` triples into `plain_text`.
fn render_regular_line(
    line: &str,
    theme: &Theme,
) -> (String, StyledText, f32, Vec<(usize, usize, String)>) {
    // ── Blockquote ────────────────────────────────────────────────────
    if let Some(content) = parse_blockquote(line) {
        let (inner_spans, raw_links) = parse_inline(content, false, false, theme);
        let inner_plain: String = inner_spans.iter().map(|s| s.text.as_str()).collect();
        // "│ " — U+2502 (3 UTF-8 bytes) + space = 4 bytes.
        let prefix = "\u{2502} ";
        let prefix_len = prefix.len(); // = 4
        let plain = format!("{prefix}{inner_plain}");
        let links = resolve_links(&raw_links, prefix_len);
        let bar_span = StyledSpan {
            text: prefix.to_string(),
            fg: Some(theme.link_fg),
            bg: None,
            bold: false,
            italic: false,
            underline: false,
        };
        let mut spans = vec![bar_span];
        spans.extend(inner_spans);
        return (plain, StyledText { spans }, 1.0, links);
    }

    // ── Bulleted list: "- item" / "* item", nested 2 spaces per level ──
    if let Some((level, content)) = parse_bullet_item(line) {
        let (inner_spans, raw_links) = parse_inline(content, false, false, theme);
        let inner_plain: String = inner_spans.iter().map(|s| s.text.as_str()).collect();
        // `2 * (level + 1)` leading spaces, then the level's bullet glyph
        // and a space — level 0 matches the pre-nesting "  • " shape.
        let indent = "  ".repeat(level + 1);
        let marker = format!("{} ", bullet_marker(level));
        let prefix = format!("{indent}{marker}");
        let prefix_len = prefix.len();
        let plain = format!("{prefix}{inner_plain}");
        let links = resolve_links(&raw_links, prefix_len);
        let indent_span = StyledSpan::plain(indent);
        let bullet_span = StyledSpan {
            text: marker,
            fg: Some(theme.accent_fg),
            bg: None,
            bold: false,
            italic: false,
            underline: false,
        };
        let mut spans = vec![indent_span, bullet_span];
        spans.extend(inner_spans);
        return (plain, StyledText { spans }, 1.0, links);
    }

    // ── Numbered list: "1. item", "2. item", …, nested 2 spaces/level ──
    if let Some((level, num, content)) = parse_ordered_item(line) {
        let (inner_spans, raw_links) = parse_inline(content, false, false, theme);
        let inner_plain: String = inner_spans.iter().map(|s| s.text.as_str()).collect();
        let marker = format!("{num}. ");
        let indent = "  ".repeat(level + 1);
        let prefix = format!("{indent}{marker}");
        let prefix_len = prefix.len();
        let plain = format!("{prefix}{inner_plain}");
        let links = resolve_links(&raw_links, prefix_len);
        let indent_span = StyledSpan::plain(indent);
        let marker_span = StyledSpan {
            text: marker,
            fg: Some(theme.accent_fg),
            bg: None,
            bold: false,
            italic: false,
            underline: false,
        };
        let mut spans = vec![indent_span, marker_span];
        spans.extend(inner_spans);
        return (plain, StyledText { spans }, 1.0, links);
    }

    // ── Heading / body ────────────────────────────────────────────────
    let (heading_level, content) = parse_heading_prefix(line);
    let scale = heading_scale(heading_level);
    let (spans, raw_links) = parse_inline(content, heading_level > 0, false, theme);
    let plain: String = spans.iter().map(|s| s.text.as_str()).collect();
    let links = resolve_links(&raw_links, 0);
    (plain, StyledText { spans }, scale, links)
}

// ── Block-level prefix detectors ───────────────────────────────────────────

/// Detect a blockquote prefix (`> ` or bare `>`).
///
/// Returns the content after the prefix, or `None` if not a blockquote.
///
/// Only single-level blockquotes are matched: `"> text"` (canonical CommonMark)
/// or `">text"` (no space, accepted as a pragmatic extension for AI output).
/// Bare `">"` (empty blockquote line) is also matched.
/// Lines that begin with `">>"` or more are **not** matched — nested
/// blockquotes are intentionally deferred (see module-level deferrals) and
/// pass through as plain text rather than being silently mis-rendered.
fn parse_blockquote(line: &str) -> Option<&str> {
    if let Some(rest) = line.strip_prefix("> ") {
        Some(rest)
    } else if line.starts_with('>') && !line.starts_with(">>") {
        // Bare ">" or ">text" (no space after the chevron).
        // We exclude ">>" and deeper to avoid silently mis-rendering nested
        // blockquotes as "│ >text" — they should just be plain text.
        Some(&line[1..])
    } else {
        None
    }
}

/// Nesting level implied by a list item's leading-space count: 2 spaces per
/// level, floor-divided — `0`/`1` leading spaces is level 0 (top-level),
/// `2`/`3` is level 1, and so on. This is a pragmatic approximation (real
/// CommonMark nesting depends on the parent marker's own width), not a full
/// list-item-width-aware parser.
fn list_indent_level(line: &str) -> (usize, &str) {
    let trimmed = line.trim_start_matches(' ');
    let spaces = line.len() - trimmed.len();
    (spaces / 2, trimmed)
}

/// Detect a bullet list item (`- ` or `* ` prefix, optionally indented for
/// nesting).
///
/// Returns `(level, item_content)`, or `None`.
fn parse_bullet_item(line: &str) -> Option<(usize, &str)> {
    let (level, rest) = list_indent_level(line);
    if let Some(rest) = rest.strip_prefix("- ") {
        Some((level, rest))
    } else if let Some(rest) = rest.strip_prefix("* ") {
        Some((level, rest))
    } else {
        None
    }
}

/// Detect an ordered list item (`N. ` prefix where N is one or more digits,
/// optionally indented for nesting).
///
/// Returns `(level, number, item_content)`, or `None`.
fn parse_ordered_item(line: &str) -> Option<(usize, u32, &str)> {
    let (level, rest) = list_indent_level(line);
    let bytes = rest.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == 0 {
        return None;
    }
    if i >= bytes.len() || bytes[i] != b'.' {
        return None;
    }
    if i + 1 >= bytes.len() || bytes[i + 1] != b' ' {
        return None;
    }
    let num: u32 = rest[..i].parse().ok()?;
    Some((level, num, &rest[i + 2..]))
}

/// The bullet glyph for nesting `level` (0-based): `•` / `◦` / `▪`, cycling
/// every 3 levels so a deeply nested list still reads as alternating rather
/// than collapsing to one repeated glyph.
fn bullet_marker(level: usize) -> char {
    match level % 3 {
        0 => '\u{2022}', // • BULLET
        1 => '\u{25E6}', // ◦ WHITE BULLET
        _ => '\u{25AA}', // ▪ BLACK SMALL SQUARE
    }
}

/// Whether `line` matches a block-level prefix other than a pipe table
/// (blockquote, list item, heading). The table scanner in
/// [`render_markdown_to_styled`] skips a line matching one of these so a
/// list item or heading that happens to contain a `|` is never mistaken for
/// a table header.
fn line_is_other_block_prefix(line: &str) -> bool {
    parse_blockquote(line).is_some()
        || parse_bullet_item(line).is_some()
        || parse_ordered_item(line).is_some()
        || parse_heading_prefix(line).0 > 0
}

/// Detect a heading prefix (`# `, `## `, `### `).
///
/// Returns `(level, content_after_prefix)`.  Level 0 means no heading.
fn parse_heading_prefix(line: &str) -> (u8, &str) {
    if let Some(rest) = line.strip_prefix("### ") {
        (3, rest)
    } else if let Some(rest) = line.strip_prefix("## ") {
        (2, rest)
    } else if let Some(rest) = line.strip_prefix("# ") {
        (1, rest)
    } else {
        (0, line)
    }
}

/// Map heading level to font-scale multiplier.
///
/// `pub(crate)` so [`crate::a11y::content::markdown_a11y_children`] can
/// recover the level from [`RenderedMarkdown::line_scales`] without
/// duplicating the `1`/`2`/`3` → `2.0`/`1.5`/`1.2` mapping as a second,
/// independently-maintained literal table.
pub(crate) fn heading_scale(level: u8) -> f32 {
    match level {
        1 => 2.0,
        2 => 1.5,
        3 => 1.2,
        _ => 1.0,
    }
}

// ── Pipe tables ─────────────────────────────────────────────────────────────

/// A table column's alignment, from its separator-row cell's colons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TableAlign {
    Left,
    Right,
    Center,
}

/// Split one pipe-table row into its cell texts, or `None` if `line` has no
/// `|` at all (not a table row).
///
/// A leading and/or trailing `|` (the common `| a | b |` shape) is stripped
/// before splitting; a row without outer pipes (`a | b`) is also accepted.
/// Each cell is trimmed. Escaped pipes (`\|`) are **not** honoured — a cell
/// is split on every literal `|`.
fn split_table_row(line: &str) -> Option<Vec<&str>> {
    let trimmed = line.trim();
    if !trimmed.contains('|') {
        return None;
    }
    let inner = trimmed.strip_prefix('|').unwrap_or(trimmed);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    if inner.trim().is_empty() {
        return None;
    }
    Some(inner.split('|').map(str::trim).collect())
}

/// Parse a table separator row (`|---|:---:|---:|`) into one [`TableAlign`]
/// per column, or `None` if any cell isn't a valid separator (optional `:`,
/// one or more `-`, optional `:`, nothing else).
fn parse_separator_row(line: &str) -> Option<Vec<TableAlign>> {
    let cells = split_table_row(line)?;
    cells
        .iter()
        .map(|cell| {
            let left = cell.starts_with(':');
            let right = cell.ends_with(':');
            if cell.len() < left as usize + right as usize {
                return None;
            }
            let dashes = &cell[left as usize..cell.len() - right as usize];
            if dashes.is_empty() || !dashes.bytes().all(|b| b == b'-') {
                return None;
            }
            Some(match (left, right) {
                (true, true) => TableAlign::Center,
                (false, true) => TableAlign::Right,
                _ => TableAlign::Left,
            })
        })
        .collect()
}

/// Whether `lines` begins with a valid pipe-table header + separator (and,
/// if so, how many lines — header, separator, and every contiguous body
/// row after it — the whole block occupies).
///
/// A header/separator pair is valid when both rows are pipe rows and carry
/// the **same** cell count; a mismatch (or a separator row that doesn't
/// parse) means `lines[0]` is not a table and is rendered as a plain line
/// instead. Body rows are consumed greedily while they still look like
/// pipe rows (contain at least one `|`); the first row that doesn't, or
/// running out of input, ends the table.
fn detect_table_block(lines: &[&str]) -> Option<usize> {
    if lines.len() < 2 {
        return None;
    }
    let header = split_table_row(lines[0])?;
    let aligns = parse_separator_row(lines[1])?;
    if header.len() != aligns.len() {
        return None;
    }
    let mut consumed = 2;
    while consumed < lines.len() && split_table_row(lines[consumed]).is_some() {
        consumed += 1;
    }
    Some(consumed)
}

/// A table border/rule span over `text`, coloured with [`Theme::muted_fg`].
fn table_glyph_span(text: impl Into<String>, theme: &Theme) -> StyledSpan {
    StyledSpan {
        text: text.into(),
        fg: Some(theme.muted_fg),
        bg: None,
        bold: false,
        italic: false,
        underline: false,
    }
}

/// Render one table row (header or body) into `result`: a `│`-bordered
/// line with each cell padded to `widths[i]` per `aligns[i]`.
///
/// `cells` are `(plain, spans, raw_links)` triples already produced by
/// [`parse_inline`] — the header's call passes `bold = true`, a body row's
/// passes `bold = false`.
fn push_table_row(
    result: &mut RenderedMarkdown,
    cells: &[(String, Vec<StyledSpan>, Vec<RawLink>)],
    widths: &[usize],
    aligns: &[TableAlign],
    theme: &Theme,
) {
    let line_idx = result.lines.len();
    let mut spans = vec![table_glyph_span("\u{2502}", theme)]; // │
    let mut plain = String::from('\u{2502}');

    for (i, (cell_plain, cell_spans, cell_links)) in cells.iter().enumerate() {
        let width = widths.get(i).copied().unwrap_or(1);
        let align = aligns.get(i).copied().unwrap_or(TableAlign::Left);
        let pad_total = width.saturating_sub(display_width(cell_plain));
        let (pad_left, pad_right) = match align {
            TableAlign::Left => (0, pad_total),
            TableAlign::Right => (pad_total, 0),
            TableAlign::Center => (pad_total / 2, pad_total - pad_total / 2),
        };

        let left_pad = format!(" {}", " ".repeat(pad_left));
        plain.push_str(&left_pad);
        spans.push(StyledSpan::plain(left_pad));

        let cell_start = plain.len();
        plain.push_str(cell_plain);
        spans.extend(cell_spans.clone());
        for (start, end, url) in resolve_links(cell_links, cell_start) {
            result.links.push((line_idx, start..end, url));
        }

        let right_pad = format!("{} ", " ".repeat(pad_right));
        plain.push_str(&right_pad);
        spans.push(StyledSpan::plain(right_pad));
        spans.push(table_glyph_span("\u{2502}", theme)); // │
        plain.push('\u{2502}');
    }

    result.lines.push(StyledText { spans });
    result.line_text.push(plain);
    result.line_scales.push(1.0);
}

/// Render the separator row as a `├──┼──┤`-shaped rule sized to `widths`,
/// rather than showing the raw `|---|---|` markdown syntax.
fn push_table_rule(result: &mut RenderedMarkdown, widths: &[usize], theme: &Theme) {
    let mut rule = String::from('\u{251c}'); // ├
    for (i, width) in widths.iter().enumerate() {
        if i > 0 {
            rule.push('\u{253c}'); // ┼
        }
        for _ in 0..width + 2 {
            rule.push('\u{2500}'); // ─
        }
    }
    rule.push('\u{2524}'); // ┤
    let span = table_glyph_span(rule.clone(), theme);
    result.lines.push(StyledText { spans: vec![span] });
    result.line_text.push(rule);
    result.line_scales.push(1.0);
}

/// Render a validated table block (`lines[0]` the header, `lines[1]` the
/// separator, `lines[2..]` the body rows) into `result`: one output line
/// per input line, so the vector-length invariant holds across the block
/// exactly as it does for a fenced code block.
fn render_table_block(lines: &[&str], theme: &Theme, result: &mut RenderedMarkdown) {
    let header_cells = split_table_row(lines[0]).unwrap_or_default();
    let aligns = parse_separator_row(lines[1]).unwrap_or_default();
    let col_count = header_cells.len();

    let parse_cell = |cell: &str, bold: bool| -> (String, Vec<StyledSpan>, Vec<RawLink>) {
        let (spans, links) = parse_inline(cell, bold, false, theme);
        let plain: String = spans.iter().map(|s| s.text.as_str()).collect();
        (plain, spans, links)
    };

    let header_parsed: Vec<_> = header_cells.iter().map(|c| parse_cell(c, true)).collect();
    let body_parsed: Vec<Vec<_>> = lines[2..]
        .iter()
        .map(|line| {
            let row = split_table_row(line).unwrap_or_default();
            (0..col_count)
                .map(|ci| parse_cell(row.get(ci).copied().unwrap_or(""), false))
                .collect()
        })
        .collect();

    let mut widths = vec![1usize; col_count];
    for (i, (plain, _, _)) in header_parsed.iter().enumerate() {
        widths[i] = widths[i].max(display_width(plain));
    }
    for row in &body_parsed {
        for (i, (plain, _, _)) in row.iter().enumerate() {
            widths[i] = widths[i].max(display_width(plain));
        }
    }

    push_table_row(result, &header_parsed, &widths, &aligns, theme);
    push_table_rule(result, &widths, theme);
    for row in &body_parsed {
        push_table_row(result, row, &widths, &aligns, theme);
    }
}

// ── Link side-channel helper ───────────────────────────────────────────────

/// Resolve [`RawLink`]s to `(byte_start, byte_end, url)` triples into a
/// line's plain text.
///
/// `prefix_len` is the byte length of any block-level prefix prepended
/// before `inner_plain` in the final `plain` string (e.g. `"  • "` = 6
/// bytes for a bullet item, `0` for body text).
///
/// Each link's position comes from the `plain_offset` recorded by
/// [`parse_inline`] as spans were built — not reconstructed by text
/// search — so links whose visible text coincidentally appears as prose
/// earlier on the same line are still resolved to the correct position.
fn resolve_links(raw_links: &[RawLink], prefix_len: usize) -> Vec<(usize, usize, String)> {
    raw_links
        .iter()
        .map(|link| {
            let start = prefix_len + link.plain_offset;
            let end = start + link.text.len();
            (start, end, link.url.clone())
        })
        .collect()
}

// ── Inline span parser ─────────────────────────────────────────────────────

/// Parse inline markdown in `text` with the given base `bold`/`italic` flags,
/// returning a flat list of [`StyledSpan`]s and any [`RawLink`]s found.
///
/// Delimiters are matched left-to-right with the following priority:
///
/// 1. `` ` ``…`` ` `` — inline code (no further parsing inside)
/// 2. `[text](url)` — link (no emphasis parsing inside the link text)
/// 3. `**` / `__` — bold (content is recursively parsed)
/// 4. `*` / `_` — italic (content is recursively parsed)
///
/// Emphasis (`*`/`_`) delimiters obey a CommonMark-style **flanking** rule so
/// that intraword and dangling delimiters are *not* mistaken for emphasis:
///
/// * `the foo_bar and baz_qux funcs` — the `_`s are intraword, so no emphasis
///   fires (critical for `snake_case` identifiers in review-findings bodies).
/// * `a * b * c` — the `*`s are surrounded by whitespace, so they cannot open
///   or close emphasis.
///
/// A delimiter is only treated as emphasis when it can *open* at its position
/// **and** a later delimiter that can *close* exists.  Otherwise it is emitted
/// as literal plain text.  See [`can_open`] / [`can_close`].
///
/// Unmatched or non-flanking delimiters are treated as literal plain text.
fn parse_inline(
    text: &str,
    bold: bool,
    italic: bool,
    theme: &Theme,
) -> (Vec<StyledSpan>, Vec<RawLink>) {
    let mut spans: Vec<StyledSpan> = Vec::new();
    let mut links: Vec<RawLink> = Vec::new();
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut pos = 0usize;
    let mut plain_start = 0usize;
    // `plain_offset` tracks the cumulative byte count of all span text
    // produced so far.  When a link span is emitted we record its start
    // offset here so `RawLink::plain_offset` points directly to the right
    // position — no after-the-fact text search required.
    let mut plain_offset = 0usize;

    while pos < len {
        let b = bytes[pos];

        // ── Inline code: `...` ───────────────────────────────────────────
        if b == b'`' {
            let after = pos + 1;
            if let Some(close_rel) = text[after..].find('`') {
                // Flush plain text before this code span.
                if plain_start < pos {
                    let chunk = &text[plain_start..pos];
                    plain_offset += chunk.len();
                    spans.push(make_span(chunk, bold, italic, None));
                }
                let code_text = &text[after..after + close_rel];
                // `accent_fg` is the closest Theme field to "code_fg".
                // It is a distinct light-blue that reads as "special" text,
                // consistent with how many dark editors colour inline code.
                // Inline code keeps the surrounding `bold` (so a code span in a
                // heading stays bold) but is never italicised.
                spans.push(StyledSpan {
                    text: code_text.to_string(),
                    fg: Some(theme.accent_fg),
                    bg: None,
                    bold,
                    italic: false,
                    underline: false,
                });
                plain_offset += code_text.len();
                pos = after + close_rel + 1;
                plain_start = pos;
                continue;
            }
            // No closing backtick — treat as plain text, advance past it.
            pos += 1;
            continue;
        }

        // ── Link: [text](url) ────────────────────────────────────────────
        if b == b'[' {
            if let Some((link_text, url, after)) = parse_link(text, pos) {
                if plain_start < pos {
                    let chunk = &text[plain_start..pos];
                    plain_offset += chunk.len();
                    spans.push(make_span(chunk, bold, italic, None));
                }
                // Record the link's start offset *before* advancing plain_offset.
                let link_start_in_plain = plain_offset;
                spans.push(StyledSpan {
                    text: link_text.to_string(),
                    fg: Some(theme.link_fg),
                    bg: None,
                    bold: false,
                    italic: false,
                    underline: true,
                });
                plain_offset += link_text.len();
                links.push(RawLink {
                    text: link_text.to_string(),
                    url: url.to_string(),
                    plain_offset: link_start_in_plain,
                });
                pos = after;
                plain_start = pos;
                continue;
            }
            // No valid link syntax — treat `[` as plain text.
            pos += 1;
            continue;
        }

        // ── Bold: **...** / __...__ ──────────────────────────────────────
        if (b == b'*' || b == b'_') && pos + 1 < len && bytes[pos + 1] == b {
            let run_end = pos + 2;
            if can_open(text, pos, run_end, b) {
                if let Some(close) = find_emphasis_close(text, run_end, b, 2) {
                    if plain_start < pos {
                        let chunk = &text[plain_start..pos];
                        plain_offset += chunk.len();
                        spans.push(make_span(chunk, bold, italic, None));
                    }
                    let inner = &text[run_end..close];
                    let offset_before_inner = plain_offset;
                    let (inner_spans, mut inner_links) = parse_inline(inner, true, italic, theme);
                    // Adjust inner link offsets: they are relative to `inner`'s
                    // plain text, so add our current plain_offset before them.
                    for lnk in &mut inner_links {
                        lnk.plain_offset += offset_before_inner;
                    }
                    plain_offset += inner_spans.iter().map(|s| s.text.len()).sum::<usize>();
                    spans.extend(inner_spans);
                    links.extend(inner_links);
                    pos = close + 2;
                    plain_start = pos;
                    continue;
                }
            }
            // Cannot open, or no valid close — emit both chars as plain text.
            pos += 2;
            continue;
        }

        // ── Italic: *...* / _..._ ────────────────────────────────────────
        // This branch only fires when the bold branch above did not match,
        // i.e. the current character is a lone `*` / `_`.
        if b == b'*' || b == b'_' {
            let run_end = pos + 1;
            if can_open(text, pos, run_end, b) {
                if let Some(close) = find_emphasis_close(text, run_end, b, 1) {
                    if plain_start < pos {
                        let chunk = &text[plain_start..pos];
                        plain_offset += chunk.len();
                        spans.push(make_span(chunk, bold, italic, None));
                    }
                    let inner = &text[run_end..close];
                    let offset_before_inner = plain_offset;
                    let (inner_spans, mut inner_links) = parse_inline(inner, bold, true, theme);
                    for lnk in &mut inner_links {
                        lnk.plain_offset += offset_before_inner;
                    }
                    plain_offset += inner_spans.iter().map(|s| s.text.len()).sum::<usize>();
                    spans.extend(inner_spans);
                    links.extend(inner_links);
                    pos = close + 1;
                    plain_start = pos;
                    continue;
                }
            }
            // Non-flanking or unmatched delimiter — leave as plain text.
            pos += 1;
            continue;
        }

        pos += 1;
    }

    // Flush any remaining plain text.
    if plain_start < len {
        spans.push(make_span(&text[plain_start..], bold, italic, None));
    }

    (spans, links)
}

// ── Link syntax parser ─────────────────────────────────────────────────────

/// Attempt to parse a Markdown link starting at `start` (which must be `[`).
///
/// Returns `(link_text, url, byte_after)` on success, or `None` if the
/// text at `start` does not form a valid `[text](url)` pattern.
///
/// Known limitation: URLs containing `)` are truncated at the first `)`.
/// This is a deliberate first-cut simplification.
fn parse_link(text: &str, start: usize) -> Option<(&str, &str, usize)> {
    let bytes = text.as_bytes();
    let len = bytes.len();

    // Scan forward to find the matching `]`, tracking bracket nesting.
    let mut i = start + 1;
    let mut depth = 1i32;
    while i < len {
        match bytes[i] {
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            b'\\' if i + 1 < len => {
                // Skip escaped character.
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    if depth != 0 || i >= len {
        return None;
    }

    let close_bracket = i; // index of `]`
    let link_text = &text[start + 1..close_bracket];

    // Require `(` immediately after `]`.
    let after_bracket = close_bracket + 1;
    if after_bracket >= len || bytes[after_bracket] != b'(' {
        return None;
    }

    let url_start = after_bracket + 1;
    // Find the closing `)`.  Simple scan — does not handle nested parens.
    let url_end = text[url_start..].find(')')?;
    let url = &text[url_start..url_start + url_end];
    let after = url_start + url_end + 1;

    Some((link_text, url, after))
}

// ── Flanking rules (CommonMark-subset) ─────────────────────────────────────

/// The character immediately before byte index `pos` in `text` (None at start).
fn char_before(text: &str, pos: usize) -> Option<char> {
    text[..pos].chars().next_back()
}

/// The character immediately at/after byte index `pos` in `text` (None at end).
fn char_at(text: &str, pos: usize) -> Option<char> {
    text[pos..].chars().next()
}

/// A boundary char (None = start/end of string) counts as whitespace for the
/// purpose of flanking classification.
fn is_ws_boundary(c: Option<char>) -> bool {
    match c {
        None => true,
        Some(ch) => ch.is_whitespace(),
    }
}

/// ASCII/Unicode punctuation classification used by the flanking rules.
fn is_punct(c: Option<char>) -> bool {
    matches!(c, Some(ch) if ch.is_ascii_punctuation())
}

/// A delimiter run spanning bytes `start..end` is **left-flanking** if it is
/// not followed by whitespace, and either not followed by punctuation or both
/// preceded and (effectively) bounded by whitespace/punctuation.
fn is_left_flanking(text: &str, start: usize, end: usize) -> bool {
    let after = char_at(text, end);
    let before = char_before(text, start);
    if is_ws_boundary(after) {
        return false;
    }
    !is_punct(after) || is_ws_boundary(before) || is_punct(before)
}

/// A delimiter run spanning bytes `start..end` is **right-flanking** if it is
/// not preceded by whitespace, and either not preceded by punctuation or both
/// followed and (effectively) bounded by whitespace/punctuation.
fn is_right_flanking(text: &str, start: usize, end: usize) -> bool {
    let before = char_before(text, start);
    let after = char_at(text, end);
    if is_ws_boundary(before) {
        return false;
    }
    !is_punct(before) || is_ws_boundary(after) || is_punct(after)
}

/// Whether a delimiter run of `delim` (`b'*'` or `b'_'`) spanning bytes
/// `start..end` can *open* emphasis at its position.
///
/// `*` may open whenever it is left-flanking (intraword `*` is permitted by
/// CommonMark).  `_` additionally must not be intraword: it may only open when
/// it is left-flanking and either not right-flanking or preceded by
/// punctuation — this is what stops `foo_bar` from italicising.
fn can_open(text: &str, start: usize, end: usize, delim: u8) -> bool {
    let left = is_left_flanking(text, start, end);
    if delim == b'*' {
        left
    } else {
        left && (!is_right_flanking(text, start, end) || is_punct(char_before(text, start)))
    }
}

/// Whether a delimiter run of `delim` spanning bytes `start..end` can *close*
/// emphasis.  Mirror image of [`can_open`].
fn can_close(text: &str, start: usize, end: usize, delim: u8) -> bool {
    let right = is_right_flanking(text, start, end);
    if delim == b'*' {
        right
    } else {
        right && (!is_left_flanking(text, start, end) || is_punct(char_at(text, end)))
    }
}

/// Scan forward from byte index `from` for a delimiter run of `delim` whose
/// length is at least `run` and that satisfies [`can_close`].  Returns the byte
/// index of the start of the closing run (the last `run` delimiters of it), or
/// `None` if no valid closer exists.
fn find_emphasis_close(text: &str, from: usize, delim: u8, run: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = from;
    while i < len {
        if bytes[i] == delim {
            let mut j = i;
            while j < len && bytes[j] == delim {
                j += 1;
            }
            let this_run = j - i;
            // A non-empty span is required, so the closer must start after
            // `from`; `from == i` would mean empty content, skip it.
            if this_run >= run && i > from && can_close(text, i, j, delim) {
                return Some(j - run);
            }
            i = j;
        } else {
            i += 1;
        }
    }
    None
}

/// Construct a [`StyledSpan`] with the given style flags and optional
/// foreground colour.
fn make_span(text: &str, bold: bool, italic: bool, fg: Option<crate::types::Color>) -> StyledSpan {
    StyledSpan {
        text: text.to_string(),
        fg,
        bg: None,
        bold,
        italic,
        underline: false,
    }
}

// ── Tests ──────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Theme;

    // ── Vector-length invariant ────────────────────────────────────────

    #[test]
    fn output_vectors_are_length_aligned() {
        let inputs = &[
            "",
            "plain text",
            "# Heading",
            "line one\nline two\nline three",
            "**bold** and *italic* and `code`",
            "# H1\n## H2\n### H3\nbody",
            // New constructs must also maintain the invariant.
            "- bullet item",
            "1. numbered item",
            "> blockquote",
            "```rust\nfn main() {}\n```",
            "see [link](http://example.com) here",
            // Unclosed code block.
            "```\nunclosed",
        ];
        let theme = Theme::default();
        for input in inputs {
            let r = render_markdown_to_styled(input, &theme);
            assert_eq!(
                r.lines.len(),
                r.line_text.len(),
                "line_text length mismatch for input {input:?}"
            );
            assert_eq!(
                r.lines.len(),
                r.line_scales.len(),
                "line_scales length mismatch for input {input:?}"
            );
        }
    }

    // ── Headings ───────────────────────────────────────────────────────

    #[test]
    fn h1_produces_scale_2_and_bold_span() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("# Hello", &theme);
        assert_eq!(r.lines.len(), 1);
        assert!(
            (r.line_scales[0] - 2.0).abs() < f32::EPSILON,
            "H1 scale should be 2.0"
        );
        assert!(
            r.lines[0].spans.iter().any(|s| s.bold),
            "H1 should produce at least one bold span"
        );
        assert_eq!(r.line_text[0], "Hello");
    }

    #[test]
    fn h2_produces_scale_1_5_and_bold_span() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("## World", &theme);
        assert!(
            (r.line_scales[0] - 1.5).abs() < f32::EPSILON,
            "H2 scale should be 1.5"
        );
        assert!(r.lines[0].spans.iter().any(|s| s.bold));
    }

    #[test]
    fn h3_produces_scale_1_2_and_bold_span() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("### Section", &theme);
        assert!(
            (r.line_scales[0] - 1.2).abs() < f32::EPSILON,
            "H3 scale should be 1.2"
        );
        assert!(r.lines[0].spans.iter().any(|s| s.bold));
    }

    #[test]
    fn body_line_has_scale_1_0() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("Just text", &theme);
        assert!(
            (r.line_scales[0] - 1.0).abs() < f32::EPSILON,
            "body scale should be 1.0"
        );
    }

    #[test]
    fn heading_plain_text_is_content_without_hashes() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("# My Heading", &theme);
        assert_eq!(r.line_text[0], "My Heading");
    }

    // ── Bold ───────────────────────────────────────────────────────────

    #[test]
    fn double_asterisk_bold() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("**bold**", &theme);
        assert_eq!(r.lines.len(), 1);
        let bold_spans: Vec<_> = r.lines[0].spans.iter().filter(|s| s.bold).collect();
        assert!(!bold_spans.is_empty(), "expected at least one bold span");
        assert!(bold_spans.iter().any(|s| s.text == "bold"));
    }

    #[test]
    fn double_underscore_bold() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("__bold__", &theme);
        assert!(r.lines[0].spans.iter().any(|s| s.bold && s.text == "bold"));
    }

    // ── Italic ─────────────────────────────────────────────────────────

    #[test]
    fn single_asterisk_italic() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("*italic*", &theme);
        assert_eq!(r.lines.len(), 1);
        let italic_spans: Vec<_> = r.lines[0].spans.iter().filter(|s| s.italic).collect();
        assert!(
            !italic_spans.is_empty(),
            "expected at least one italic span"
        );
        assert!(italic_spans.iter().any(|s| s.text == "italic"));
    }

    #[test]
    fn single_underscore_italic() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("_italic_", &theme);
        assert!(r.lines[0]
            .spans
            .iter()
            .any(|s| s.italic && s.text == "italic"));
    }

    // ── Inline code ────────────────────────────────────────────────────

    #[test]
    fn backtick_code_span_uses_accent_fg() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("`code`", &theme);
        assert_eq!(r.lines.len(), 1);
        let code_spans: Vec<_> = r.lines[0]
            .spans
            .iter()
            .filter(|s| s.fg == Some(theme.accent_fg))
            .collect();
        assert!(!code_spans.is_empty(), "expected a code-colored span");
        assert!(code_spans.iter().any(|s| s.text == "code"));
    }

    #[test]
    fn backtick_code_is_not_bold_or_italic() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("`code`", &theme);
        let code_spans: Vec<_> = r.lines[0]
            .spans
            .iter()
            .filter(|s| s.fg == Some(theme.accent_fg))
            .collect();
        for s in &code_spans {
            assert!(!s.bold, "inline code should not be bold");
            assert!(!s.italic, "inline code should not be italic");
        }
    }

    // ── Mixed inline on one line ────────────────────────────────────────

    #[test]
    fn mixed_inline_styles_split_into_correct_spans() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("**bold** and *italic* and `code`", &theme);
        assert_eq!(r.lines.len(), 1);
        let spans = &r.lines[0].spans;

        assert!(
            spans.iter().any(|s| s.bold && s.text.contains("bold")),
            "missing bold span; spans: {spans:?}"
        );
        assert!(
            spans.iter().any(|s| s.italic && s.text.contains("italic")),
            "missing italic span; spans: {spans:?}"
        );
        assert!(
            spans
                .iter()
                .any(|s| s.fg == Some(theme.accent_fg) && s.text.contains("code")),
            "missing code span; spans: {spans:?}"
        );
        assert!(
            spans.iter().any(|s| s.text.contains(" and ")),
            "expected plain ' and ' separator; spans: {spans:?}"
        );
        assert_eq!(r.line_text[0], "bold and italic and code");
    }

    #[test]
    fn bold_italic_combined_in_heading() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("# *emphasized heading*", &theme);
        assert!(
            r.lines[0].spans.iter().any(|s| s.bold && s.italic),
            "expected bold+italic span inside heading; spans: {:?}",
            r.lines[0].spans
        );
    }

    // ── Multi-line input ───────────────────────────────────────────────

    #[test]
    fn multi_line_all_three_heading_levels() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("# H1\n## H2\n### H3\nbody", &theme);
        assert_eq!(r.lines.len(), 4);
        assert!((r.line_scales[0] - 2.0).abs() < f32::EPSILON);
        assert!((r.line_scales[1] - 1.5).abs() < f32::EPSILON);
        assert!((r.line_scales[2] - 1.2).abs() < f32::EPSILON);
        assert!((r.line_scales[3] - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn empty_input_produces_empty_vectors() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("", &theme);
        assert!(r.lines.is_empty());
        assert!(r.line_text.is_empty());
        assert!(r.line_scales.is_empty());
    }

    #[test]
    fn plain_text_passes_through_unchanged() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("Hello, world!", &theme);
        assert_eq!(r.line_text[0], "Hello, world!");
        assert_eq!(r.lines[0].spans.len(), 1);
        assert!(!r.lines[0].spans[0].bold);
        assert!(!r.lines[0].spans[0].italic);
        assert!(r.lines[0].spans[0].fg.is_none());
    }

    // ── Edge cases ─────────────────────────────────────────────────────

    #[test]
    fn unmatched_delimiter_treated_as_plain_text() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("price is $5*2", &theme);
        assert_eq!(r.line_text[0], "price is $5*2");
        assert!(r.lines[0].spans.iter().all(|s| !s.italic));
    }

    // ── Flanking / intraword emphasis guards ───────────────────────────

    #[test]
    fn intraword_underscores_do_not_italicise() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("the foo_bar and baz_qux funcs", &theme);
        assert!(
            r.lines[0].spans.iter().all(|s| !s.italic),
            "intraword underscores must not italicise; spans: {:?}",
            r.lines[0].spans
        );
        assert_eq!(r.line_text[0], "the foo_bar and baz_qux funcs");
    }

    #[test]
    fn whitespace_flanked_asterisks_do_not_italicise() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("a * b * c", &theme);
        assert!(
            r.lines[0].spans.iter().all(|s| !s.italic),
            "whitespace-flanked asterisks must not italicise; spans: {:?}",
            r.lines[0].spans
        );
        assert_eq!(r.line_text[0], "a * b * c");
    }

    #[test]
    fn single_snake_case_underscore_is_literal() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("render_markdown_to_styled does work", &theme);
        assert!(r.lines[0].spans.iter().all(|s| !s.italic));
        assert_eq!(r.line_text[0], "render_markdown_to_styled does work");
    }

    #[test]
    fn intraword_double_underscore_does_not_bold() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("foo__bar__baz", &theme);
        assert!(
            r.lines[0].spans.iter().all(|s| !s.bold),
            "intraword __ must not bold; spans: {:?}",
            r.lines[0].spans
        );
        assert_eq!(r.line_text[0], "foo__bar__baz");
    }

    #[test]
    fn well_formed_emphasis_still_works_after_flanking_guard() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("use *italic* and _also_ and **bold**", &theme);
        let spans = &r.lines[0].spans;
        assert!(spans.iter().any(|s| s.italic && s.text == "italic"));
        assert!(spans.iter().any(|s| s.italic && s.text == "also"));
        assert!(spans.iter().any(|s| s.bold && s.text == "bold"));
    }

    #[test]
    fn inline_code_in_heading_stays_bold() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("# the `fn` keyword", &theme);
        let code_span = r.lines[0]
            .spans
            .iter()
            .find(|s| s.fg == Some(theme.accent_fg))
            .expect("expected an inline-code span in the heading");
        assert!(code_span.bold, "inline code in a heading should be bold");
        assert!(!code_span.italic);
    }

    #[test]
    fn heading_with_no_content_is_still_a_heading() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("# ", &theme);
        assert!((r.line_scales[0] - 2.0).abs() < f32::EPSILON);
    }

    #[test]
    fn hash_without_space_is_not_a_heading() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("#title", &theme);
        assert!(
            (r.line_scales[0] - 1.0).abs() < f32::EPSILON,
            "should be body, not heading"
        );
        assert_eq!(r.line_text[0], "#title");
    }

    // ── Bulleted lists ─────────────────────────────────────────────────

    #[test]
    fn dash_bullet_emits_bullet_glyph_and_accent() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("- hello", &theme);
        assert_eq!(r.lines.len(), 1);
        // plain text includes the "• " marker.
        assert!(
            r.line_text[0].contains('\u{2022}'),
            "plain text must contain bullet glyph; got: {:?}",
            r.line_text[0]
        );
        assert!(
            r.line_text[0].contains("hello"),
            "plain text must include the item content"
        );
        // The bullet span is coloured with accent_fg.
        assert!(
            r.lines[0]
                .spans
                .iter()
                .any(|s| s.fg == Some(theme.accent_fg) && s.text.contains('\u{2022}')),
            "expected an accent-coloured bullet span; spans: {:?}",
            r.lines[0].spans
        );
    }

    #[test]
    fn asterisk_bullet_emits_bullet_glyph() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("* world", &theme);
        assert!(r.line_text[0].contains('\u{2022}'));
        assert!(r.line_text[0].contains("world"));
    }

    #[test]
    fn bullet_item_inline_markup_is_parsed() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("- **bold** item", &theme);
        assert!(
            r.lines[0].spans.iter().any(|s| s.bold && s.text == "bold"),
            "inline bold inside bullet must be parsed; spans: {:?}",
            r.lines[0].spans
        );
        assert_eq!(r.line_text[0], "  \u{2022} bold item");
    }

    #[test]
    fn bullet_scale_is_1_0() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("- item", &theme);
        assert!((r.line_scales[0] - 1.0).abs() < f32::EPSILON);
    }

    // ── Numbered lists ─────────────────────────────────────────────────

    #[test]
    fn numbered_list_emits_number_and_accent() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("1. first", &theme);
        assert_eq!(r.lines.len(), 1);
        assert!(
            r.line_text[0].contains("1."),
            "plain text must contain the marker"
        );
        assert!(r.line_text[0].contains("first"));
        assert!(
            r.lines[0]
                .spans
                .iter()
                .any(|s| s.fg == Some(theme.accent_fg) && s.text.contains("1.")),
            "expected accent-coloured marker span; spans: {:?}",
            r.lines[0].spans
        );
    }

    #[test]
    fn numbered_list_multi_digit() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("10. tenth", &theme);
        assert!(r.line_text[0].contains("10."));
        assert!(r.line_text[0].contains("tenth"));
    }

    #[test]
    fn numbered_list_inline_markup_is_parsed() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("2. *italic* content", &theme);
        assert!(
            r.lines[0]
                .spans
                .iter()
                .any(|s| s.italic && s.text == "italic"),
            "inline italic inside numbered item must be parsed; spans: {:?}",
            r.lines[0].spans
        );
    }

    #[test]
    fn numbered_scale_is_1_0() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("3. item", &theme);
        assert!((r.line_scales[0] - 1.0).abs() < f32::EPSILON);
    }

    // ── Fenced code blocks ─────────────────────────────────────────────

    #[test]
    fn code_block_three_lines_produce_three_entries() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("```rust\nfn main() {}\n```", &theme);
        assert_eq!(r.lines.len(), 3, "fence-open, content, fence-close");
        // All three lines must have scale 1.0.
        for scale in &r.line_scales {
            assert!((scale - 1.0).abs() < f32::EPSILON);
        }
    }

    #[test]
    fn code_block_open_fence_shows_language_header() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("```rust\ncode\n```", &theme);
        // The opening fence renders the language as a dim header — NOT the
        // raw ``` delimiter.
        assert_eq!(r.line_text[0], "  rust");
        assert!(
            r.lines[0]
                .spans
                .iter()
                .any(|s| s.fg == Some(theme.muted_fg) && s.text == "rust"),
            "opening fence must show the language in muted_fg; spans: {:?}",
            r.lines[0].spans
        );
    }

    #[test]
    fn code_block_open_fence_without_lang_is_blank() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("```\ncode\n```", &theme);
        // An untagged fence has no header text — just a blank cap row.
        assert_eq!(r.line_text[0], "");
        assert!(r.lines[0].spans.is_empty());
    }

    #[test]
    fn code_block_close_fence_is_blank() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("```rust\ncode\n```", &theme);
        // The closing fence is a blank row — the ``` delimiter is never shown.
        assert_eq!(r.line_text[2], "");
        assert!(r.lines[2].spans.is_empty());
    }

    #[test]
    fn code_block_never_emits_raw_backtick_fences() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("```rust\nlet x = 1;\n```", &theme);
        // No rendered line may contain the literal ``` fence delimiter.
        assert!(
            r.line_text.iter().all(|l| !l.contains("```")),
            "raw ``` fences must not leak into rendered text; got: {:?}",
            r.line_text
        );
    }

    #[test]
    fn code_block_content_has_code_rail() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("```\nlet x = 1;\n```", &theme);
        // Content lines are prefixed with the heavy-bar code rail.
        assert_eq!(r.line_text[1], "  \u{2503} let x = 1;");
        assert!(
            r.lines[1]
                .spans
                .iter()
                .any(|s| s.fg == Some(theme.muted_fg) && s.text.contains('\u{2503}')),
            "expected a muted_fg rail span; spans: {:?}",
            r.lines[1].spans
        );
    }

    #[test]
    fn code_block_content_line_uses_foreground() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("```\ncontent\n```", &theme);
        let content = r.lines[1]
            .spans
            .iter()
            .find(|s| s.text == "content")
            .expect("expected a span carrying the code content");
        assert_eq!(
            content.fg,
            Some(theme.foreground),
            "code content must use foreground fg"
        );
    }

    #[test]
    fn code_block_content_not_emphasis_parsed() {
        let theme = Theme::default();
        // **bold** inside a code block must NOT produce a bold span.
        let r = render_markdown_to_styled("```\n**not bold**\n```", &theme);
        assert!(
            r.lines[1].spans.iter().all(|s| !s.bold),
            "content inside code block must not be emphasis-parsed"
        );
        // The rail prefix is added but the code text is otherwise verbatim.
        assert_eq!(r.line_text[1], "  \u{2503} **not bold**");
    }

    #[test]
    fn code_block_range_side_channel_populated() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("```rust\nfn f() {}\n```", &theme);
        assert_eq!(r.code_blocks.len(), 1);
        let cb = &r.code_blocks[0];
        assert_eq!(cb.fence_open, 0);
        assert_eq!(cb.fence_close, Some(2));
        assert_eq!(cb.lang.as_deref(), Some("rust"));
    }

    #[test]
    fn code_block_no_lang_tag() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("```\ncode\n```", &theme);
        assert_eq!(r.code_blocks.len(), 1);
        assert!(r.code_blocks[0].lang.is_none());
    }

    #[test]
    fn unclosed_code_block_recorded_with_no_close() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("```\nline1\nline2", &theme);
        assert_eq!(r.lines.len(), 3);
        assert_eq!(r.code_blocks.len(), 1);
        assert_eq!(r.code_blocks[0].fence_open, 0);
        assert!(r.code_blocks[0].fence_close.is_none());
    }

    // ── Links ──────────────────────────────────────────────────────────

    #[test]
    fn link_emits_underlined_link_fg_span() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("[click here](http://example.com)", &theme);
        assert_eq!(r.lines.len(), 1);
        let link_span = r.lines[0]
            .spans
            .iter()
            .find(|s| s.text == "click here")
            .expect("expected a span with the link text");
        assert!(link_span.underline, "link span must be underlined");
        assert_eq!(
            link_span.fg,
            Some(theme.link_fg),
            "link span must use link_fg"
        );
    }

    #[test]
    fn link_plain_text_is_link_text_not_url() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("[label](http://example.com)", &theme);
        assert_eq!(r.line_text[0], "label");
    }

    #[test]
    fn link_side_channel_populated() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("[label](http://example.com)", &theme);
        assert_eq!(r.links.len(), 1);
        let (line_idx, ref range, ref url) = r.links[0];
        assert_eq!(line_idx, 0);
        assert_eq!(&r.line_text[0][range.clone()], "label");
        assert_eq!(url, "http://example.com");
    }

    #[test]
    fn link_inside_body_text_mixed() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("see [docs](http://docs.example.com) for more", &theme);
        assert_eq!(r.line_text[0], "see docs for more");
        assert_eq!(r.links.len(), 1);
        let (_, ref range, _) = r.links[0];
        assert_eq!(&r.line_text[0][range.clone()], "docs");
    }

    #[test]
    fn link_side_channel_byte_range_matches_plain_text() {
        // Multiple links on one line — ranges must point to the correct text.
        let theme = Theme::default();
        let r = render_markdown_to_styled("[alpha](http://a.com) and [beta](http://b.com)", &theme);
        assert_eq!(r.links.len(), 2);
        let (_, ref r0, ref u0) = r.links[0];
        let (_, ref r1, ref u1) = r.links[1];
        assert_eq!(&r.line_text[0][r0.clone()], "alpha");
        assert_eq!(u0, "http://a.com");
        assert_eq!(&r.line_text[0][r1.clone()], "beta");
        assert_eq!(u1, "http://b.com");
    }

    // ── Link byte-range correctness (duplicate text before the link) ───

    /// Regression test for the `resolve_links` bug: when the link text also
    /// appears as ordinary prose *before* the actual link on the same line,
    /// the recorded byte range must point to the link occurrence — not the
    /// first (plain-text) occurrence.
    #[test]
    fn link_range_correct_when_text_appears_before_link() {
        let theme = Theme::default();
        // "see foo and [foo](http://example.com)" — "foo" appears twice in the
        // plain text, but only the second occurrence is the link.
        let r = render_markdown_to_styled("see foo and [foo](http://example.com)", &theme);
        assert_eq!(r.links.len(), 1);
        let (_, ref range, ref url) = r.links[0];
        // plain text is "see foo and foo" (15 bytes).
        // The link "foo" must be at 12..15, NOT at 4..7.
        assert_eq!(
            &r.line_text[0][range.clone()],
            "foo",
            "byte range must point to the link occurrence, not the plain-text occurrence; \
             line_text={:?}, range={range:?}",
            r.line_text[0]
        );
        let start = range.start;
        assert_eq!(
            start, 12,
            "link must start at byte 12 (after 'see foo and '), got {start}"
        );
        assert_eq!(url, "http://example.com");
    }

    #[test]
    fn link_range_correct_inside_bold_when_text_appears_before() {
        let theme = Theme::default();
        // "alpha **[alpha](url)**" — "alpha" appears as plain prose then as link.
        let r = render_markdown_to_styled("alpha **[alpha](url)**", &theme);
        assert_eq!(r.links.len(), 1);
        let (_, ref range, _) = r.links[0];
        assert_eq!(
            &r.line_text[0][range.clone()],
            "alpha",
            "byte range must target the bold-link occurrence; line_text={:?}, range={range:?}",
            r.line_text[0]
        );
        // plain text is "alpha alpha" (11 bytes); link must be at 6..11.
        assert_eq!(range.start, 6, "link must start after leading 'alpha '");
    }

    // ── render_markdown_to_styled_wrapped ──────────────────────────────

    #[test]
    fn wrapped_empty_input_is_no_op() {
        let theme = Theme::default();
        let r = render_markdown_to_styled_wrapped("", &theme, 40);
        assert!(r.lines.is_empty(), "empty input must produce no lines");
        assert!(r.line_text.is_empty());
        assert!(r.line_scales.is_empty());
    }

    #[test]
    fn wrapped_short_line_unchanged() {
        let theme = Theme::default();
        // "Hello" fits within width=40.
        let base = render_markdown_to_styled("Hello", &theme);
        let wrapped = render_markdown_to_styled_wrapped("Hello", &theme, 40);
        assert_eq!(wrapped.lines.len(), 1);
        assert_eq!(wrapped.line_text[0], base.line_text[0]);
    }

    #[test]
    fn wrapped_long_paragraph_produces_multiple_rows() {
        let theme = Theme::default();
        let input =
            "This is a long sentence that should be wrapped at a relatively small width here.";
        let r = render_markdown_to_styled_wrapped(input, &theme, 20);
        assert!(
            r.lines.len() > 1,
            "long line should produce more than one visual row"
        );
        // All three primary vectors must be length-aligned.
        assert_eq!(
            r.lines.len(),
            r.line_text.len(),
            "line_text length mismatch"
        );
        assert_eq!(
            r.lines.len(),
            r.line_scales.len(),
            "line_scales length mismatch"
        );
        // Every individual row must fit within the requested width.
        for (i, lt) in r.line_text.iter().enumerate() {
            assert!(
                lt.chars().count() <= 20,
                "wrapped row {i} exceeds width 20: {:?}",
                lt
            );
        }
        // Joining the rows with spaces should reconstruct the original words.
        let joined = r.line_text.join(" ");
        assert!(
            joined.contains("long sentence"),
            "original words must survive wrapping"
        );
    }

    #[test]
    fn wrapped_overlong_word_hard_splits() {
        let theme = Theme::default();
        // Single 20-char word with no spaces — must hard-split at width=10.
        let input = "abcdefghijklmnopqrst";
        let r = render_markdown_to_styled_wrapped(input, &theme, 10);
        assert!(
            r.lines.len() >= 2,
            "overlong word must produce at least 2 rows after hard split"
        );
        assert_eq!(
            r.line_text[0].chars().count(),
            10,
            "first row must be exactly width chars for a hard split"
        );
        assert_eq!(r.line_text[1], "klmnopqrst");
        // All vectors length-aligned.
        assert_eq!(r.lines.len(), r.line_text.len());
        assert_eq!(r.lines.len(), r.line_scales.len());
    }

    #[test]
    fn wrapped_code_block_not_wrapped() {
        let theme = Theme::default();
        // Code-block content is a single very long line; it must not be wrapped.
        let long_code =
            "fn very_long_function_name_that_exceeds_any_reasonable_width(arg: usize) -> usize { arg }";
        let input = format!("```rust\n{long_code}\n```");
        let base = render_markdown_to_styled(&input, &theme);
        let wrapped = render_markdown_to_styled_wrapped(&input, &theme, 20);
        // Wrapping must not expand the code block — same number of total lines.
        assert_eq!(
            base.lines.len(),
            wrapped.lines.len(),
            "code block must not be wrapped into extra rows"
        );
        // The content line (index 1) must be verbatim.
        assert_eq!(
            base.line_text[1], wrapped.line_text[1],
            "code-block content must be unchanged by wrapping"
        );
        // code_blocks side-channel must still be present and correct.
        assert_eq!(wrapped.code_blocks.len(), 1);
        assert_eq!(wrapped.code_blocks[0].fence_open, 0);
        assert_eq!(wrapped.code_blocks[0].fence_close, Some(2));
    }

    #[test]
    fn wrapped_code_block_indices_remapped_when_body_lines_precede_it() {
        let theme = Theme::default();
        // A long body paragraph (will wrap to multiple rows) followed by a code block.
        // The code_blocks indices in the wrapped output must point to the correct rows.
        let input =
            "This paragraph is longer than twenty characters and will wrap.\n```rust\nlet x = 1;\n```";
        let wrapped = render_markdown_to_styled_wrapped(input, &theme, 20);
        assert_eq!(wrapped.code_blocks.len(), 1);
        let cb = &wrapped.code_blocks[0];
        // The opening fence must be in the wrapped output at the correct row.
        assert_eq!(
            wrapped.line_text[cb.fence_open], "  rust",
            "fence_open must point to the lang-header row"
        );
        if let Some(close) = cb.fence_close {
            assert!(
                wrapped.line_text[close].is_empty(),
                "fence_close must point to the blank closing row"
            );
        }
    }

    #[test]
    fn wrapped_styled_spans_preserved_at_wrap_boundary() {
        let theme = Theme::default();
        // "aaa **bold text** bbb" → plain = "aaa bold text bbb" (17 chars).
        // At width=8: `text_util::wrap_spans` packs greedily up to the
        // budget ("aaa" + " " + "bold" == 8 cells fits on one row).
        // The result is "aaa bold" / "text bbb" (2 rows).
        let r = render_markdown_to_styled_wrapped("aaa **bold text** bbb", &theme, 8);
        assert_eq!(
            r.lines.len(),
            2,
            "expected 2 visual rows; got: {:?}",
            r.line_text
        );
        assert_eq!(r.line_text[0], "aaa bold");
        assert_eq!(r.line_text[1], "text bbb");
        // Row 0 must contain a bold span with text "bold".
        assert!(
            r.lines[0].spans.iter().any(|s| s.bold && s.text == "bold"),
            "bold styling must be present on row 0; spans: {:?}",
            r.lines[0].spans
        );
        // Row 1 must start with a bold span carrying "text".
        assert!(
            r.lines[1].spans.iter().any(|s| s.bold && s.text == "text"),
            "bold must continue at start of row 1; spans: {:?}",
            r.lines[1].spans
        );
        // " bbb" at the end of row 1 must NOT be bold.
        let bbb_span = r.lines[1]
            .spans
            .iter()
            .find(|s| s.text.trim() == "bbb")
            .expect("expected a span containing 'bbb'");
        assert!(
            !bbb_span.bold,
            "non-bold text after bold span must stay non-bold"
        );
    }

    #[test]
    fn wrapped_cjk_wraps_at_display_width_not_char_count() {
        // 6 CJK characters = 6 chars but 12 display cells. A
        // display-width-aware wrapper must wrap after 3 characters (6 cells).
        let theme = Theme::default();
        let r = render_markdown_to_styled_wrapped("中文中文中文", &theme, 6);
        assert!(
            r.lines.len() >= 2,
            "6 CJK chars (12 cells) at a 6-cell budget must wrap into \
             at least 2 rows; got: {:?}",
            r.line_text
        );
        for (i, lt) in r.line_text.iter().enumerate() {
            assert!(
                crate::text_util::display_width(lt) <= 6,
                "row {i} exceeds the 6-cell budget: {lt:?}"
            );
        }
    }

    #[test]
    fn wrapped_mixed_ascii_and_cjk_wraps_by_display_width_not_char_count() {
        // "ab 中文" is 5 *characters* (a, b, space, 中, 文) but 7 *display
        // cells* (1+1+1+2+2). The display-width-aware wrapper must wrap it
        // into two rows.
        let theme = Theme::default();
        let input = "ab 中文";
        assert!(
            input.chars().count() <= 6,
            "test fixture must reproduce the naive char-count false negative"
        );
        assert!(
            crate::text_util::display_width(input) > 6,
            "test fixture must actually exceed the cell budget"
        );
        let r = render_markdown_to_styled_wrapped(input, &theme, 6);
        assert!(
            r.lines.len() >= 2,
            "mixed ASCII+CJK line exceeding the cell budget must wrap into \
             at least 2 rows; got: {:?}",
            r.line_text
        );
        for (i, lt) in r.line_text.iter().enumerate() {
            assert!(
                crate::text_util::display_width(lt) <= 6,
                "row {i} exceeds the 6-cell budget: {lt:?}"
            );
        }
        // No glyph may be split across rows: rejoining (with the single
        // separating space collapsed back in by word-wrap, same as the
        // existing bold-boundary test) must reproduce the non-space
        // characters of the original line, in order.
        let rejoined_non_space: String = r
            .line_text
            .iter()
            .flat_map(|s| s.chars())
            .filter(|c| !c.is_whitespace())
            .collect();
        let original_non_space: String = input.chars().filter(|c| !c.is_whitespace()).collect();
        assert_eq!(rejoined_non_space, original_non_space);
    }

    #[test]
    fn wrapped_link_on_the_first_row_stays_on_the_first_row() {
        let theme = Theme::default();
        let input = "See [docs](https://example.com/docs) for the short version.";
        let base = render_markdown_to_styled(input, &theme);
        assert_eq!(base.links.len(), 1);
        let wrapped = wrap_rendered_markdown(&base, &theme, 20);
        assert!(wrapped.lines.len() > 1, "fixture should actually wrap");
        assert_eq!(wrapped.links.len(), 1);
        let (row, range, url) = &wrapped.links[0];
        assert_eq!(*row, 0);
        assert_eq!(url, "https://example.com/docs");
        assert_eq!(&wrapped.line_text[*row][range.clone()], "docs");
    }

    #[test]
    fn wrapped_link_past_the_first_row_is_remapped_to_its_own_row() {
        let theme = Theme::default();
        let input =
            "A long sentence pushes the link past the first wrapped row [docs](https://example.com/docs) here.";
        let base = render_markdown_to_styled(input, &theme);
        assert_eq!(base.links.len(), 1);
        let wrapped = wrap_rendered_markdown(&base, &theme, 20);
        assert!(
            wrapped.lines.len() > 2,
            "fixture should wrap into several rows; got {:?}",
            wrapped.line_text
        );
        assert_eq!(wrapped.links.len(), 1);
        let (row, range, url) = &wrapped.links[0];
        assert!(
            *row > 0,
            "the link should land on a continuation row, not row 0"
        );
        assert_eq!(url, "https://example.com/docs");
        assert_eq!(&wrapped.line_text[*row][range.clone()], "docs");
    }

    #[test]
    fn wrapped_link_inside_a_wrapped_blockquote_continuation_row_is_remapped_past_its_prefix() {
        let theme = Theme::default();
        let input =
            "> A long blockquote line pushes the link past its own wrap boundary to [docs](https://example.com/docs) here.";
        let base = render_markdown_to_styled(input, &theme);
        assert_eq!(base.links.len(), 1);
        let wrapped = wrap_rendered_markdown(&base, &theme, 20);
        assert!(wrapped.lines.len() > 1, "fixture should actually wrap");
        assert_eq!(wrapped.links.len(), 1);
        let (row, range, url) = &wrapped.links[0];
        assert_eq!(url, "https://example.com/docs");
        let row_text = &wrapped.line_text[*row];
        assert!(
            row_text.starts_with('\u{2502}'),
            "the link's row should still carry the blockquote bar prefix: {row_text:?}"
        );
        assert_eq!(&row_text[range.clone()], "docs");
    }

    #[test]
    fn wrapped_all_vectors_length_aligned_for_various_inputs() {
        let inputs: &[&str] = &[
            "",
            "short",
            "a very long line that should definitely be wrapped because it exceeds the width",
            "# Heading that is also quite long and might wrap at small widths",
            "- bullet item that is a bit on the long side",
            "1. numbered item with some extra text to trigger wrapping",
            "> blockquote with plenty of words to cause a line break",
            "```rust\nfn main() {}\n```",
            "paragraph\n```rust\ncode\n```\nmore paragraph",
        ];
        let theme = Theme::default();
        for input in inputs {
            let r = render_markdown_to_styled_wrapped(input, &theme, 30);
            assert_eq!(
                r.lines.len(),
                r.line_text.len(),
                "line_text mismatch for {input:?}"
            );
            assert_eq!(
                r.lines.len(),
                r.line_scales.len(),
                "line_scales mismatch for {input:?}"
            );
        }
    }

    #[test]
    fn wrapped_blockquote_continuation_rows_carry_pipe_glyph() {
        let theme = Theme::default();
        // A long blockquote that will produce multiple visual rows at width=20.
        // Plain text is "│ This is a long blockquote that will definitely wrap"
        // (~52 chars), so it must wrap.
        let input = "> This is a long blockquote that will definitely wrap";
        let r = render_markdown_to_styled_wrapped(input, &theme, 20);
        assert!(
            r.lines.len() >= 2,
            "long blockquote should produce ≥2 visual rows; got: {:?}",
            r.line_text
        );
        // Every row (including continuation rows) must carry the │ glyph in
        // its plain text.
        for (i, lt) in r.line_text.iter().enumerate() {
            assert!(
                lt.starts_with('\u{2502}'),
                "blockquote row {i} must start with │; got: {:?}",
                lt
            );
        }
        // Every row must have a link_fg span containing the │ glyph.
        for (i, styled) in r.lines.iter().enumerate() {
            assert!(
                styled
                    .spans
                    .iter()
                    .any(|s| s.fg == Some(theme.link_fg) && s.text.contains('\u{2502}')),
                "blockquote row {i} must have a link_fg │ span; spans: {:?}",
                styled.spans
            );
        }
        // All three primary vectors must remain length-aligned.
        assert_eq!(r.lines.len(), r.line_text.len());
        assert_eq!(r.lines.len(), r.line_scales.len());
    }

    // ── Blockquotes ────────────────────────────────────────────────────

    #[test]
    fn blockquote_emits_bar_glyph_and_link_fg() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("> quoted text", &theme);
        assert_eq!(r.lines.len(), 1);
        // The bar span uses link_fg.
        assert!(
            r.lines[0]
                .spans
                .iter()
                .any(|s| s.fg == Some(theme.link_fg) && s.text.contains('\u{2502}')),
            "expected a link_fg bar span; spans: {:?}",
            r.lines[0].spans
        );
        // plain text includes the bar prefix.
        assert!(r.line_text[0].contains('\u{2502}'));
        assert!(r.line_text[0].contains("quoted text"));
    }

    #[test]
    fn blockquote_inline_markup_is_parsed() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("> **bold** inside quote", &theme);
        assert!(
            r.lines[0].spans.iter().any(|s| s.bold && s.text == "bold"),
            "inline bold inside blockquote must be parsed; spans: {:?}",
            r.lines[0].spans
        );
    }

    #[test]
    fn blockquote_scale_is_1_0() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("> quote", &theme);
        assert!((r.line_scales[0] - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn blockquote_link_inside_quote_tracked() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("> see [here](http://example.com)", &theme);
        assert_eq!(r.links.len(), 1);
        let (line_idx, ref range, ref url) = r.links[0];
        assert_eq!(line_idx, 0);
        assert_eq!(&r.line_text[0][range.clone()], "here");
        assert_eq!(url, "http://example.com");
    }

    // ── Nested lists ────────────────────────────────────────────────────

    #[test]
    fn nested_bullet_indents_further_than_its_parent() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("- top\n  - nested", &theme);
        assert_eq!(r.lines.len(), 2);
        let top_indent = r.line_text[0].find("top").unwrap();
        let nested_indent = r.line_text[1].find("nested").unwrap();
        assert!(
            nested_indent > top_indent,
            "nested item must indent further than its parent; top={:?} nested={:?}",
            r.line_text[0],
            r.line_text[1]
        );
    }

    #[test]
    fn nested_bullet_uses_a_different_marker_glyph() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("- top\n  - nested", &theme);
        assert!(
            r.line_text[0].contains('\u{2022}'),
            "top: {:?}",
            r.line_text[0]
        );
        assert!(
            r.line_text[1].contains('\u{25E6}'),
            "nested item must use the level-1 marker glyph; got: {:?}",
            r.line_text[1]
        );
    }

    #[test]
    fn doubly_nested_bullet_indents_past_its_single_nested_parent() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("- a\n  - b\n    - c", &theme);
        assert_eq!(r.lines.len(), 3);
        let a = r.line_text[0].find('a').unwrap();
        let b = r.line_text[1].find('b').unwrap();
        let c = r.line_text[2].find('c').unwrap();
        assert!(
            a < b && b < c,
            "each level must indent further: {:?}",
            r.line_text
        );
        assert!(r.line_text[2].contains('\u{25AA}'));
    }

    #[test]
    fn nested_ordered_item_indents_and_keeps_its_own_number() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("1. top\n  2. nested", &theme);
        assert_eq!(r.lines.len(), 2);
        assert!(r.line_text[1].contains("2."));
        let top_indent = r.line_text[0].find("top").unwrap();
        let nested_indent = r.line_text[1].find("nested").unwrap();
        assert!(nested_indent > top_indent);
    }

    #[test]
    fn nested_bullet_inline_markup_still_parsed() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("- top\n  - **bold** nested", &theme);
        assert!(
            r.lines[1].spans.iter().any(|s| s.bold && s.text == "bold"),
            "inline bold inside a nested bullet must still be parsed; spans: {:?}",
            r.lines[1].spans
        );
    }

    #[test]
    fn nested_bullet_scale_is_1_0() {
        let theme = Theme::default();
        let r = render_markdown_to_styled("- top\n  - nested", &theme);
        assert!((r.line_scales[1] - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn top_level_bullet_output_is_unchanged_by_nesting_support() {
        // A non-nested bullet must render byte-for-byte as it did before
        // nested lists existed — the level-0 prefix is unchanged.
        let theme = Theme::default();
        let r = render_markdown_to_styled("- hello", &theme);
        assert_eq!(r.line_text[0], "  \u{2022} hello");
    }

    // ── Pipe tables ─────────────────────────────────────────────────────

    #[test]
    fn well_formed_table_produces_header_rule_and_body_rows() {
        let theme = Theme::default();
        let md = "| A | B |\n|---|---|\n| 1 | 2 |";
        let r = render_markdown_to_styled(md, &theme);
        assert_eq!(r.lines.len(), 3, "header + rule + one body row");
        assert_eq!(r.tables.len(), 1);
        assert_eq!(r.tables[0], 0..3);
        // Header and body cells are present, bordered with │.
        assert!(r.line_text[0].contains('A') && r.line_text[0].contains('B'));
        assert!(r.line_text[0].starts_with('\u{2502}'));
        assert!(r.line_text[2].contains('1') && r.line_text[2].contains('2'));
        // The separator row is never the raw `|---|---|` text.
        assert!(!r.line_text[1].contains('|'));
        assert!(!r.line_text[1].contains('-') || r.line_text[1].contains('\u{2500}'));
    }

    #[test]
    fn table_header_row_is_bold() {
        let theme = Theme::default();
        let md = "| Name |\n|---|\n| cell |";
        let r = render_markdown_to_styled(md, &theme);
        assert!(
            r.lines[0].spans.iter().any(|s| s.bold && s.text == "Name"),
            "header cell must be bold; spans: {:?}",
            r.lines[0].spans
        );
        assert!(
            r.lines[2].spans.iter().all(|s| s.text != "cell" || !s.bold),
            "body cell must not be bold; spans: {:?}",
            r.lines[2].spans
        );
    }

    #[test]
    fn table_columns_are_padded_to_the_widest_cell() {
        let theme = Theme::default();
        let md = "| short | a much longer header |\n|---|---|\n| x | y |";
        let r = render_markdown_to_styled(md, &theme);
        // Every row must be the same display width (columns aligned).
        let widths: Vec<usize> = r.line_text.iter().map(|l| display_width(l)).collect();
        assert!(
            widths.iter().all(|w| *w == widths[0]),
            "every table row must share the same width; widths={widths:?}, lines={:?}",
            r.line_text
        );
    }

    #[test]
    fn table_right_alignment_pads_on_the_left() {
        let theme = Theme::default();
        let md = "| num |\n|---:|\n| 1 |\n| 22222 |";
        let r = render_markdown_to_styled(md, &theme);
        // The short cell "1" must have more leading space before it than
        // the long cell "22222" (right-aligned).
        let short_pos = r.line_text[2].find('1').unwrap();
        let long_pos = r.line_text[3].find('2').unwrap();
        assert!(
            short_pos > long_pos,
            "right-aligned short cell must be padded further right; \
             short_row={:?} long_row={:?}",
            r.line_text[2],
            r.line_text[3]
        );
    }

    #[test]
    fn table_cell_link_side_channel_resolves_correctly() {
        let theme = Theme::default();
        let md = "| link |\n|---|\n| [docs](http://example.com) |";
        let r = render_markdown_to_styled(md, &theme);
        assert_eq!(r.links.len(), 1);
        let (line_idx, ref range, ref url) = r.links[0];
        assert_eq!(line_idx, 2);
        assert_eq!(&r.line_text[2][range.clone()], "docs");
        assert_eq!(url, "http://example.com");
    }

    #[test]
    fn malformed_table_missing_separator_is_left_as_text() {
        let theme = Theme::default();
        // A pipe row with no valid separator row after it is not a table.
        let md = "| A | B |\nnot a separator";
        let r = render_markdown_to_styled(md, &theme);
        assert!(r.tables.is_empty(), "must not detect a table");
        assert_eq!(r.lines.len(), 2);
        // The header-shaped line passes through plain, raw pipes intact.
        assert_eq!(r.line_text[0], "| A | B |");
    }

    #[test]
    fn malformed_table_column_count_mismatch_is_left_as_text() {
        let theme = Theme::default();
        // Header has 2 columns, separator only 1 — mismatched, not a table.
        let md = "| A | B |\n|---|\n| 1 | 2 |";
        let r = render_markdown_to_styled(md, &theme);
        assert!(r.tables.is_empty(), "must not detect a table");
        assert_eq!(r.lines.len(), 3);
    }

    #[test]
    fn separator_cell_of_bare_colon_does_not_panic() {
        let theme = Theme::default();
        // A separator cell that is just ":" has no dashes once both the
        // left- and right-align colon are stripped; it must be rejected
        // without the slice-math underflowing.
        let md = "a | b\n: | :";
        let r = render_markdown_to_styled(md, &theme);
        assert!(r.tables.is_empty(), "must not detect a table");
    }

    #[test]
    fn separator_cell_of_two_colons_does_not_panic() {
        let theme = Theme::default();
        // "::" leaves an empty dash run after stripping both colons.
        let md = "| x |\n|::|";
        let r = render_markdown_to_styled(md, &theme);
        assert!(r.tables.is_empty(), "must not detect a table");
    }

    #[test]
    fn separator_row_of_single_colon_does_not_panic() {
        let theme = Theme::default();
        let md = "| x |\n|:|";
        let r = render_markdown_to_styled(md, &theme);
        assert!(r.tables.is_empty(), "must not detect a table");
    }

    #[test]
    fn horizontal_rule_like_line_is_not_mistaken_for_a_table() {
        let theme = Theme::default();
        // A bare "---" line (setext underline / hr) has no pipe, so the
        // table scanner must never fire on it.
        let md = "word\n---";
        let r = render_markdown_to_styled(md, &theme);
        assert!(r.tables.is_empty());
    }

    #[test]
    fn table_inside_other_block_prefix_is_not_detected() {
        let theme = Theme::default();
        // A heading line containing a pipe must never be treated as a
        // table header, even if the next line looks like a separator.
        let md = "# a | b\n---|---";
        let r = render_markdown_to_styled(md, &theme);
        assert!(r.tables.is_empty());
        assert!(
            (r.line_scales[0] - 2.0).abs() < f32::EPSILON,
            "line 0 stays a heading"
        );
    }

    // ── wrap_rendered_markdown / markdown_rows ─────────────────────────

    #[test]
    fn wrap_rendered_markdown_matches_the_string_based_wrapper() {
        let theme = Theme::default();
        let input = "This is a long sentence that should be wrapped at a small width.";
        let base = render_markdown_to_styled(input, &theme);
        let via_string = render_markdown_to_styled_wrapped(input, &theme, 20);
        let via_rendered = wrap_rendered_markdown(&base, &theme, 20);
        assert_eq!(via_string.line_text, via_rendered.line_text);
        assert_eq!(via_string.line_scales, via_rendered.line_scales);
    }

    #[test]
    fn wrap_rendered_markdown_never_wraps_a_table_row() {
        let theme = Theme::default();
        let md = "| a very long header that would otherwise wrap |\n|---|\n| cell |";
        let base = render_markdown_to_styled(md, &theme);
        let wrapped = wrap_rendered_markdown(&base, &theme, 10);
        // Still exactly 3 lines — the table was not expanded by wrapping.
        assert_eq!(wrapped.lines.len(), 3);
        assert_eq!(wrapped.tables.len(), 1);
        assert_eq!(wrapped.tables[0], 0..3);
    }

    #[test]
    fn markdown_rows_wraps_at_a_word_boundary() {
        let theme = Theme::default();
        let input = "one two three four five six seven eight";
        let rendered = render_markdown_to_styled(input, &theme);
        let rows = markdown_rows(&rendered, &theme, 12);
        assert!(rows.len() > 1, "expected multiple wrapped rows");
        for row in &rows {
            let text: String = row.spans.iter().map(|s| s.text.as_str()).collect();
            assert!(
                display_width(&text) <= 12,
                "row exceeds the requested width: {text:?}"
            );
            // No row may start or end mid-word (word-boundary wrap).
            assert!(
                !text.starts_with(' '),
                "row must not start with a stray space: {text:?}"
            );
        }
    }

    #[test]
    fn markdown_rows_continuation_row_falls_back_to_body_scale() {
        let theme = Theme::default();
        let input = "# A heading long enough to need to wrap across two rows";
        let rendered = render_markdown_to_styled(input, &theme);
        let rows = markdown_rows(&rendered, &theme, 20);
        assert!(rows.len() > 1, "expected the heading to wrap");
        assert!((rows[0].scale - 2.0).abs() < f32::EPSILON);
        assert!((rows[1].scale - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn markdown_rows_indent_is_zero() {
        let theme = Theme::default();
        let rendered = render_markdown_to_styled("- a\n  - b", &theme);
        let rows = markdown_rows(&rendered, &theme, 40);
        assert!(rows.iter().all(|r| r.indent == 0.0));
    }

    #[test]
    fn markdown_rows_nested_list_indentation_survives_wrapping() {
        let theme = Theme::default();
        let rendered = render_markdown_to_styled("- top item\n  - nested item here", &theme);
        let rows = markdown_rows(&rendered, &theme, 200);
        assert_eq!(rows.len(), 2);
        let top_text: String = rows[0].spans.iter().map(|s| s.text.as_str()).collect();
        let nested_text: String = rows[1].spans.iter().map(|s| s.text.as_str()).collect();
        let top_indent = top_text.find("top").unwrap();
        let nested_indent = nested_text.find("nested").unwrap();
        assert!(
            nested_indent > top_indent,
            "nested row must still indent further than its parent after markdown_rows; \
             top={top_text:?} nested={nested_text:?}"
        );
    }

    /// A wrapped line whose segments aren't verbatim substrings of its
    /// plain text (a whitespace run next to multibyte chars) still wraps
    /// without slicing `line_text` off a char boundary, and every
    /// remapped link range stays valid into its row's text.
    #[test]
    fn wrap_rendered_markdown_keeps_multibyte_rows_on_char_boundaries() {
        let theme = Theme::default();
        let docs = [
            "*  =\u{2eed0}\u{daa2a} \u{ea426} ab cd ef gh ij kl mn",
            "x  \u{daa2a}\u{daa2a}  \u{ea426}é [l](u) \u{2eed0}  yy zz",
            "Ѩ\t¥  🕴 ж\u{feff}  ﱫ [link ж](u)  \u{202e}Ⱥ Ⱥ Ⱥ Ⱥ",
        ];
        for doc in docs {
            let base = render_markdown_to_styled(doc, &theme);
            for width in 1..24 {
                let wrapped = wrap_rendered_markdown(&base, &theme, width);
                for (row, range, _) in &wrapped.links {
                    assert!(
                        wrapped.line_text[*row].get(range.clone()).is_some(),
                        "link {range:?} invalid into row {row} at width {width} for {doc:?}"
                    );
                }
            }
        }
    }

    /// A fixed per-character pixel advance, ignoring `bold` — every
    /// `width_of` test below except the bold-specific one uses this
    /// instead of a real font, so a row's expected pixel width is
    /// exactly `8.0 * char_count` and assertions can check it directly.
    fn px_per_char(_c: char, _bold: bool) -> f32 {
        8.0
    }

    /// [`px_per_char`], but a bold char measures twice as wide — a
    /// deliberately exaggerated stand-in for a real proportional font's
    /// bold/regular gap, so a test asserting a bold run wraps earlier
    /// than its regular-weight measurement would predict can't pass by
    /// accident on a width difference too small to matter.
    fn px_per_char_bold_aware(c: char, bold: bool) -> f32 {
        if bold {
            2.0 * px_per_char(c, bold)
        } else {
            px_per_char(c, bold)
        }
    }

    #[test]
    fn wrap_rendered_markdown_px_wraps_a_long_paragraph_at_word_boundaries() {
        let theme = Theme::default();
        let input = "one two three four five six seven eight nine ten";
        let base = render_markdown_to_styled(input, &theme);
        // 12 chars * 8px = 96px.
        let wrapped = wrap_rendered_markdown_px(&base, &theme, 96.0, &px_per_char);
        assert!(wrapped.lines.len() > 1, "expected multiple wrapped rows");
        for text in &wrapped.line_text {
            assert!(
                text.chars().count() * 8 <= 96,
                "row exceeds the requested pixel width: {text:?}"
            );
            assert!(
                !text.starts_with(' '),
                "row must not start with a stray space: {text:?}"
            );
        }
        // Re-joining the rows with spaces reconstructs the original words.
        let joined = wrapped.line_text.join(" ");
        assert_eq!(
            joined.split_whitespace().collect::<Vec<_>>().join(" "),
            input
        );
    }

    #[test]
    fn wrap_rendered_markdown_px_never_wraps_a_table_row() {
        let theme = Theme::default();
        let md = "| a very long header that would otherwise wrap |\n|---|\n| cell |";
        let base = render_markdown_to_styled(md, &theme);
        let wrapped = wrap_rendered_markdown_px(&base, &theme, 80.0, &px_per_char);
        assert_eq!(wrapped.lines.len(), 3);
        assert_eq!(wrapped.tables.len(), 1);
        assert_eq!(wrapped.tables[0], 0..3);
    }

    #[test]
    fn wrap_rendered_markdown_px_is_a_noop_at_nonpositive_width() {
        let theme = Theme::default();
        let base = render_markdown_to_styled("a long enough line to need wrapping", &theme);
        for width in [0.0, -1.0, f32::NAN] {
            let wrapped = wrap_rendered_markdown_px(&base, &theme, width, &px_per_char);
            assert_eq!(wrapped.lines.len(), base.lines.len());
        }
    }

    /// A heading's own scale multiplies its real on-screen glyph size, so
    /// it must wrap against `max_width / scale` in `width_of`'s own
    /// units, not `max_width` directly — otherwise a heading twice as
    /// tall as body text would also paint twice as wide before wrapping.
    #[test]
    fn wrap_rendered_markdown_px_wraps_a_heading_at_its_own_scale() {
        let theme = Theme::default();
        let input = "# A heading long enough to need to wrap across two rows";
        let base = render_markdown_to_styled(input, &theme);
        assert_eq!(base.lines.len(), 1, "sanity: one input line");
        // scale 2.0: budget 10 chars * 8px = 80px of *scaled* glyphs, i.e.
        // 40px = 5 chars of `width_of`'s own (unscaled) measure.
        let wrapped = wrap_rendered_markdown_px(&base, &theme, 80.0, &px_per_char);
        assert!(wrapped.lines.len() > 1, "expected the heading to wrap");
        // Every row of a wrapped heading paints at the heading's own
        // scale, not body scale — on a pixel grid `line_scales` sets the
        // row's real glyph size, so a continuation row at a smaller scale
        // would paint undersized and under-fill the row height its own
        // wrap budget assumed.
        for &scale in &wrapped.line_scales {
            assert!((scale - 2.0).abs() < f32::EPSILON);
        }
        for (text, &scale) in wrapped.line_text.iter().zip(wrapped.line_scales.iter()) {
            let scaled_px = text.chars().count() as f32 * 8.0 * scale;
            assert!(
                scaled_px <= 80.0 + f32::EPSILON,
                "row {text:?} at scale {scale} paints {scaled_px}px, over the 80px budget"
            );
        }
    }

    #[test]
    fn wrap_rendered_markdown_px_reindents_a_wrapped_list_item_without_repeating_its_marker() {
        let theme = Theme::default();
        let input = "- a bulleted item with enough words in it to wrap across more than one row";
        let base = render_markdown_to_styled(input, &theme);
        let wrapped = wrap_rendered_markdown_px(&base, &theme, 96.0, &px_per_char);
        assert!(wrapped.lines.len() > 1, "expected the item to wrap");
        // Char counts, not byte offsets — the bullet glyph is multi-byte.
        let first_indent = wrapped.line_text[0]
            .chars()
            .take_while(|&c| c != 'a')
            .count();
        let continuation = &wrapped.line_text[1];
        assert!(
            !continuation.contains('\u{2022}'),
            "a continuation row must not repeat the bullet glyph: {continuation:?}"
        );
        let continuation_indent = continuation.chars().take_while(|&c| c == ' ').count();
        assert_eq!(
            continuation_indent, first_indent,
            "the continuation row must indent to the same column as the first row's content: \
             first={:?} continuation={continuation:?}",
            wrapped.line_text[0],
        );
    }

    #[test]
    fn wrap_rendered_markdown_px_numbered_list_continuation_also_reindents() {
        let theme = Theme::default();
        let input = "1. a numbered item with enough words to wrap across more than one row";
        let base = render_markdown_to_styled(input, &theme);
        let wrapped = wrap_rendered_markdown_px(&base, &theme, 96.0, &px_per_char);
        assert!(wrapped.lines.len() > 1, "expected the item to wrap");
        let continuation = &wrapped.line_text[1];
        assert!(
            !continuation.trim_start().starts_with("1."),
            "a continuation row must not repeat the `N. ` marker: {continuation:?}"
        );
        assert!(
            continuation.starts_with("   "),
            "the continuation row must still indent past the marker's own column: {continuation:?}"
        );
    }

    /// A line that fits a budget when every char measures at regular
    /// width still wraps once its bold run is measured wider than its
    /// regular-weight twin — `width_of`'s second argument (the char's
    /// owning span's [`StyledSpan::bold`]) must reach the wrap core, not
    /// just the final glyph paint.
    #[test]
    fn wrap_rendered_markdown_px_wraps_earlier_when_its_bold_run_measures_wider() {
        let theme = Theme::default();
        let input = "a **bold** b";
        let base = render_markdown_to_styled(input, &theme);
        assert_eq!(base.lines.len(), 1, "sanity: one input line");
        // Plain text is "a bold b" — 8 chars. At a bold-blind 8px/char
        // measure that's 64px, under an 80px budget: no wrap needed.
        let unwrapped = wrap_rendered_markdown_px(&base, &theme, 80.0, &px_per_char);
        assert_eq!(
            unwrapped.lines.len(),
            1,
            "sanity: fits in one row at a bold-blind measure"
        );
        // The same 80px budget, but `bold`'s own 4 chars now measure
        // 16px each (96px total) — over budget, so it must wrap.
        let wrapped = wrap_rendered_markdown_px(&base, &theme, 80.0, &px_per_char_bold_aware);
        assert!(
            wrapped.lines.len() > 1,
            "expected the bold run to push this line over budget and wrap: {:?}",
            wrapped.line_text
        );
    }

    /// [`wrap_rendered_markdown`] is the cell-grid entry point, used
    /// unconditionally — `reindent_lists` is always `false` there — so a
    /// long bulleted list item's continuation rows keep the exact TUI
    /// behaviour they always had (no re-indent) even after
    /// [`wrap_rendered_markdown_px`] starts asking for it.
    #[test]
    fn wrap_rendered_markdown_cell_grid_never_reindents_a_wrapped_list_item() {
        let theme = Theme::default();
        let input = "- a bulleted item with enough words in it to wrap across more than one row";
        let base = render_markdown_to_styled(input, &theme);
        let wrapped = wrap_rendered_markdown(&base, &theme, 12);
        assert!(wrapped.lines.len() > 1, "expected the item to wrap");
        assert!(
            !wrapped.line_text[1].starts_with(' '),
            "the cell-grid wrap must not re-indent a list continuation row: {:?}",
            wrapped.line_text[1]
        );
    }
}

/// Property tests: a markdown document is untrusted,
/// foreign input by definition — chat transcripts, README files, AI
/// output — so these hold over arbitrary strings, not just the
/// hand-picked fixtures in `mod tests` above.
#[cfg(test)]
mod proptests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        /// No input, however malformed (an unterminated code fence, a
        /// dangling `[`, a `#` with no following text, raw control
        /// bytes), may panic.
        #[test]
        fn render_markdown_never_panics(s in ".{0,4000}") {
            let theme = Theme::default();
            let _ = render_markdown_to_styled(&s, &theme);
        }

        /// Same, but from raw bytes reinterpreted lossily, so invalid
        /// UTF-8 sequences (which `String::from_utf8_lossy` turns into
        /// U+FFFD replacement characters at arbitrary byte offsets) are
        /// covered too — exactly the shape multi-byte-boundary parsing
        /// bugs hide in.
        #[test]
        fn render_markdown_never_panics_on_lossy_bytes(bytes in prop::collection::vec(any::<u8>(), 0..4000)) {
            let s = String::from_utf8_lossy(&bytes);
            let theme = Theme::default();
            let _ = render_markdown_to_styled(&s, &theme);
        }

        /// The three per-line vectors are length-aligned by contract (see
        /// this module's doc, "Side-channels") — must hold for every
        /// input, not just the fixtures that happen to be tested above.
        #[test]
        fn render_markdown_keeps_line_vectors_aligned(s in ".{0,4000}") {
            let theme = Theme::default();
            let r = render_markdown_to_styled(&s, &theme);
            prop_assert_eq!(r.lines.len(), r.line_text.len());
            prop_assert_eq!(r.lines.len(), r.line_scales.len());
        }

        /// Every recorded link's `(line_idx, byte_range)` must be a
        /// genuinely valid index into `line_text` — in bounds, and its
        /// byte range on char boundaries — or a consumer that slices
        /// `line_text[line_idx][range]` (as `blockquote_link_inside_quote_tracked`
        /// above does) panics on whatever pathological input first
        /// breaks that contract.
        #[test]
        fn render_markdown_link_ranges_are_valid_into_line_text(s in ".{0,4000}") {
            let theme = Theme::default();
            let r = render_markdown_to_styled(&s, &theme);
            for (line_idx, range, _url) in &r.links {
                prop_assert!(*line_idx < r.line_text.len());
                let line = &r.line_text[*line_idx];
                prop_assert!(range.start <= range.end);
                prop_assert!(range.end <= line.len());
                prop_assert!(line.is_char_boundary(range.start));
                prop_assert!(line.is_char_boundary(range.end));
            }
        }

        /// Same never-panics contract as [`render_markdown_never_panics`],
        /// through [`wrap_rendered_markdown`] at a narrow, fuzzed width —
        /// the path a resizing TUI/GTK `Markdown` widget drives on every
        /// layout.
        #[test]
        fn wrap_rendered_markdown_never_panics(s in ".{0,4000}", width in 0usize..40) {
            let theme = Theme::default();
            let base = render_markdown_to_styled(&s, &theme);
            let _ = wrap_rendered_markdown(&base, &theme, width);
        }

        /// Same validity contract as
        /// [`render_markdown_link_ranges_are_valid_into_line_text`], for
        /// the `links` [`wrap_rendered_markdown`] remaps onto its own
        /// (post-wrap) row indices and byte ranges — a widget slicing
        /// `line_text[line_idx][range]` to paint a link's text must never
        /// panic, however the wrap happened to split that line.
        #[test]
        fn wrap_rendered_markdown_link_ranges_are_valid_into_line_text(s in ".{0,4000}", width in 1usize..40) {
            let theme = Theme::default();
            let base = render_markdown_to_styled(&s, &theme);
            let wrapped = wrap_rendered_markdown(&base, &theme, width);
            for (line_idx, range, _url) in &wrapped.links {
                prop_assert!(*line_idx < wrapped.line_text.len());
                let line = &wrapped.line_text[*line_idx];
                prop_assert!(range.start <= range.end);
                prop_assert!(range.end <= line.len());
                prop_assert!(line.is_char_boundary(range.start));
                prop_assert!(line.is_char_boundary(range.end));
            }
        }
    }
}
