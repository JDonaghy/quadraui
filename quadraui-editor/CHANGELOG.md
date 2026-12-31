# Changelog

All notable changes to `quadraui-editor` are documented in this file. The
format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

This file starts now, not retroactively -- `quadraui-editor` has history
predating it (see `git log -- quadraui-editor`); none of it is backfilled
here. `[Unreleased]` is where changelog discipline begins for this crate.

Unlike the `quadraui` Rust crate's own `CHANGELOG.md`, entries here are
written directly under `[Unreleased]` -- there is no `changelog.d/`
fragment step for this crate (that mechanism, and
`tools/changelog_check.py`'s enforcement of it, only covers
`quadraui/src/**`). This crate versions independently of `quadraui`'s own
release cadence, by ordinary semver as its own API changes; see its
`Cargo.toml` for the shared editor-layer publishing/MSRV policy decided
once across `quadraui-text`, `quadraui-edit`, `quadraui-vim`,
`quadraui-syntax` and `quadraui-editor`.

## [Unreleased]

### Migrating from 0.1 to 0.2

0.2.0 is the editor-layer crates' one breaking batch: `quadraui-text`,
`quadraui-vim`, `quadraui-edit`, `quadraui-editor` and `quadraui-syntax`
all move to 0.2.0 together and require each other at 0.2.0, so bump every
one you depend on at once (#4048).

- **`ExState` is `#[non_exhaustive]`.** A struct literal
  (`ExState { builtins: …, ..ExState::new() }`) no longer compiles outside
  this crate. Start from `ExState::new()` and chain the new builders
  (`with_current_line`, `with_visual_range`, `with_ctx`, `with_builtins`,
  `with_mappings`, `with_registers`), or assign the `pub` fields, which
  stay public.
- `:set autoindent`/`:set ai` now toggle `quadraui-vim` 0.2's
  `HostContext::autoindent: bool`. A host that copied
  `ctx.autoindent` (an `Option<fn>`) out of `ExState::ctx` copies the
  `bool` now; see `quadraui-vim`'s migration note for the hook side.
- Key-modifier values (`Editor::handle_key`, `MappingTable::resolve`) now
  come from `quadraui-text` 0.2's `Modifiers` constants/builders; see that
  crate's migration note.

### Added

- `view_option::ViewOption`/`ViewOptionCommand`: `:set number`/`:set nu`/
  `:set wrap` and every boolean form of each (`nonumber`, `invnumber`,
  `number!`, `number?`, and the same for `wrap`) no longer answer `E518`
  — `set_option` surfaces each as an `Effect::HostCommand` carrying a
  `ViewOptionCommand`'s id, the same shape `keymap` already gets, since
  the line-number gutter and soft wrap are host state, not
  `quadraui_vim::HostContext` fields (#4116).

- `Document::fold_range_at`: the foldable range headed by a given line,
  preferring an attached `Syntax`'s parse tree
  (`quadraui_syntax::Syntax::fold_range_at`) over
  `view::folds::detect_indent_fold_range`'s indentation heuristic when one
  is attached and finds something there. `View::toggle_fold` now calls
  this instead of the indent heuristic directly, so `za` on a syntax-aware
  document folds a function/class/block, a multi-line comment or string,
  or (for Markdown) a heading's section or a fenced code block, rather
  than only ever reasoning about indentation (#4104).

- `ExState::with_current_line`, `with_visual_range`, `with_ctx`,
  `with_builtins`, `with_mappings` and `with_registers` builders (#4048).

- `Document::linear_redo_depth`: how many redo steps a linear undo
  history has queued (`None` on an undo tree). Comparing two readings tells
  exactly how far, and in which direction, the code between them moved the
  history -- which `can_redo` alone can't, since it's true after every undo.
- Ex built-ins `:j`/`:join` (with `!` and a trailing count), `:>`/`:<`
  (repeatable `>>`/`<<`, shifted by `'shiftwidth'`, trailing count anchored
  at the range's last line as in vim) and `:sort` (with `!`, `i`, `n`, `u`),
  each gated by the new `BuiltinSet::JOIN`, `BuiltinSet::SHIFT` and
  `BuiltinSet::SORT` flags, all on in `BuiltinSet::ALL`.
- `View::visible_row_count`, `View::visible_rows_window` and
  `View::row_index_for_pos`: the same row-plan [`View::visible_rows`]
  builds, without ever materializing or cloning more of it than the
  caller actually needs -- a row count alone, one frame's worth of rows
  starting anywhere in the plan, or which row a buffer position resolves
  to. The last one costs only as much as its own line's wrap segment
  count, not the whole plan, unlike resolving the same position through
  the free function `row_index_for` over an already-built `Vec`.
- `Keymap::sync_wrap`: pushes a view's `wrap`/`linebreak`/viewport width
  into its keymap before each key (default: no-op). `VimKeymap` copies it
  into its `HostContext`, so vim's `gj`/`gk`/`g0`/`g$`/… move by exactly
  the rows `visible_rows` paints; `view::wrap::wrap_segments` now
  delegates to `quadraui_vim::motion::wrap_segments` (#3934).
- `Document::revision`: an O(1) counter bumped on every content change --
  a successful `apply`, and an `undo`/`redo`/tree jump that actually
  restores a different snapshot. Lets a caller detect "did this document
  change" without diffing `text()` by content, which `undo`/`redo` need
  since they restore a whole snapshot rather than replaying an edit
  `Document::take_pending_edits` would otherwise report.
- `Editor::take_last_edits`: drains every `Edit` `Editor::finish_edit` has
  applied to any document since the last call, across every view this
  `Editor` owns. `finish_edit` already drains a document's own
  `Document::take_pending_edits` to re-map every other view open on it,
  so a host with no view of its own to resync (`quadraui::app::EditorWidget`,
  wrapping exactly one view) would otherwise see an empty queue by the
  time its own top-level call returns; this is the copy kept for it.
- `Editor::take_last_edits_overflowed`: drains whether `Editor::last_edits`
  has dropped an un-drained edit off its front (more edits piled up
  between two `take_last_edits` calls than its `MAX_LAST_EDITS` cap
  keeps) since this was last called -- lets a host applying
  `take_last_edits` incrementally to its own mirror of the document
  detect that the mirror is now wrong, instead of silently missing the
  session's oldest edits.
- `VsCodeKeymap` undoes/redoes on `Ctrl+Z`/`Ctrl+Y`/`Ctrl+Shift+Z`,
  coalesces typing bursts into one step, and restores every cursor with
  the text: undo snapshots now record the editing view's selections, put
  back on undo/redo for a keymap whose new
  `Keymap::undo_restores_selections` is `true`. New default-method
  `Keymap::undo_effects_before_key`, which `Editor::handle_key` applies
  before the key runs; `VsCodeKeymap::detach` closes an open typing burst
  (#3788). New `Editor::close_undo_burst` (backed by the default-method
  `Keymap::close_undo_burst`) closes that burst without a key, and
  `Document::can_undo` now also answers `true` for an open undo group that
  has already changed the text.
- `Document` keeps a file's line endings and encoding through load, edit
  and save (#3783): `Document::from_bytes`/`to_bytes` round-trip LF,
  CRLF, lone-CR and mixed per-line endings, final-newline presence and a
  UTF-8 BOM (UTF-16 LE/BE behind a BOM too) byte-for-byte, refusing
  binary or non-UTF-8 input with a `DecodeError`. `text()` stays the
  `"\n"`-normalised view; `to_text_with_endings`, `line_ending`,
  `line_ending_at`, `default_line_ending`, `convert_line_endings` (one
  undo step), `encoding`/`set_encoding` and `has_final_newline` read and
  change the file shape. New `document::line_endings` module
  (`LineEnding`, `LineEndings`, `Encoding`, `decode`/`encode`).
- `Editor::save` hands the host text with each line's own terminator
  rather than an LF-joined one (#3783).
- Published to crates.io: `readme`, `documentation`, `keywords`,
  `categories` and a declared `rust-version` floor (matching quadraui's
  own, since this crate is a member of quadraui's cargo workspace and
  shares its root `Cargo.lock`) (#3392).
- `Keymap::register`/`View::register`: reads a register's current
  content from the view's active keymap — `VimKeymap` delegates to
  `quadraui_vim::VimEngine::register`; `VsCodeKeymap` keeps the default
  `None` (#3805).
- `Keymap::last_key_outcome`: reports whether the active keymap's most
  recent key (or key sequence) was consumed, is still pending on more
  keys, or matched no binding at all (`quadraui_text::KeyOutcome`) —
  `VimKeymap`/`VsCodeKeymap` both delegate to their own L1 engine's
  `last_key_outcome`, so a host gets one fallback path for running its
  own bindings regardless of which keymap is active (#3772).

### Changed

- `ExState` is `#[non_exhaustive]` (#4048).
- Requires `quadraui-text`, `quadraui-vim`, `quadraui-edit` and (with the
  `syntax` feature) `quadraui-syntax` 0.2 (#4048).
- `View::set_wrap(true)` now also resets `View::scroll_left` to `0`: a
  wrapped line never scrolls horizontally, so a horizontal scroll
  position carried over from just before the switch would otherwise
  strand the viewport off to one side (#4116).

### Fixed

- All four path dependencies (`quadraui-text`, `quadraui-syntax`,
  `quadraui-edit`, `quadraui-vim`) now carry an explicit `version`
  requirement; a version-less path dependency fails `cargo package`'s
  and `cargo publish`'s registry resolution (#3392).
- `View::visible_rows`'s per-call cost no longer grows with the
  document's line count. It memoizes the plan it last built, keyed on
  `Document::revision` plus the view's own wrap/fold/viewport state:
  unchanged since then, a call just clones the memo; a single-line edit
  (an ordinary keystroke, not a line added/removed) patches only that
  line's own rows in place instead of re-walking every line. A
  non-wrapped row — the common case, and every fold header — no longer
  reads the line's text at all, just its `char` length, so a
  multi-megabyte single line no longer forces a full rope-chunk
  assembly on every cursor move or frame.
- `Editor::edit_document`/`Editor::handle_key`'s own tail
  (`clamp_views_to_document`) no longer re-assembles a line's whole text
  just to clamp a selection's column into it, on every edit, for every
  view and every selection on the document -- the same `TextBuffer::line_len`
  switch as `View::visible_rows`, and the dominant cost left on a
  multi-megabyte single line once that one was fixed.
- `View`'s row-plan cache is keyed on which `Document` it was built for,
  not just that document's revision number and the view's own geometry.
  Two documents easily share a revision (both freshly opened, or both
  edited the same number of times), so a cross-document jump that
  reassigns `View::document` without touching the cache could otherwise
  read as a hit and hand the new document the previous one's plan.
- `Document::max_line_chars` is kept current in O(1) through a
  single-line edit (an ordinary keystroke) instead of being invalidated
  on every `apply`: a line that grows past the cached max raises it in
  place; only a line that was at the max and may have shrunk below it
  forces the next read to rescan. A render path (`EditorWidget::descriptor`)
  reading this once per frame no longer pays an O(line count) rescan on
  the very next frame after every edit.
