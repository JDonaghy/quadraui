# Changelog

All notable changes to `quadraui-edit` are documented in this file. The
format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

This file starts now, not retroactively -- `quadraui-edit` has history
predating it (see `git log -- quadraui-edit`); none of it is backfilled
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

- No `quadraui-edit` item changed shape. Key-modifier values passed to
  `EditEngine::handle_key` now come from `quadraui-text` 0.2's `Modifiers`
  constants/builders (`Modifiers::CTRL`, `Modifiers::NONE.with_shift(s)`),
  since a `Modifiers { .. }` struct literal no longer compiles; see that
  crate's migration note.

### Added

- `HostContext::platform` (`Platform::WindowsLinux`, the default, or
  `Platform::Mac`, with `Platform::native`) reads keys through VS Code's
  macOS table: `Cmd` for `Ctrl`, `Option` word motions and deletes,
  `Cmd+Left`/`Right`/`Up`/`Down` line and document edges,
  `Cmd+Backspace`/`Cmd+Delete`, and the Emacs-style `Ctrl` keys (#3789).
- Auto-closing pairs: typing an opener inserts its closer, typing a closer
  steps over an auto-inserted one, `Backspace` between such a pair deletes
  both, and an opener over a selection surrounds it. Each rule has its own
  switch: `HostContext::auto_closing_brackets`, `auto_closing_quotes`,
  `auto_closing_overtype`, `auto_closing_delete`, `auto_surround` (#3789).
- `Ctrl+Shift+\` jump to bracket, `Shift+Alt+Right`/`Left` expand/shrink
  selection, `Shift+Alt+A` block comment, `Ctrl+U` cursor undo,
  `Ctrl+Shift+Alt+` arrow column selection, `Shift+Alt+I` cursors at line
  ends, `Ctrl+F2`, `Ctrl+K Ctrl+D`, `Ctrl+K Ctrl+X`, `Shift+Delete`/
  `Ctrl+Insert`/`Shift+Insert`, and `Escape` collapsing a selection (#3789).
- `Ctrl+Z` returns `Effect::Undo`, `Ctrl+Y`/`Ctrl+Shift+Z` `Effect::Redo`.
  Typing groups into one undo step per burst at every cursor, with VS
  Code's undo stops (a non-typing key, a host-moved cursor, switching
  between typing/space/delete kinds, so `hello world` undoes as ` world`
  then `hello`), via `UndoGroupBegin`/`UndoGroupEnd` effects held open
  across calls. New `EditEngine::undo_effects_before_key` (group effects
  to apply before the key's edit lands), `EditEngine::close_undo_group`,
  and `HostContext::undo_stop_pause` (optional pause stop, default off)
  (#3788).
- `Tab` inserts spaces up to the next `indent_size` stop (or a `\t`) at
  every cursor, and indents every touched line when a selection spans
  lines or covers a whole line; `Shift+Tab` (and `BackTab`) outdents
  (#3787).
- `Enter` copies the current line's indentation, adds a level after an
  opening bracket and splits an empty bracket pair over three lines. A
  host supplies language rules through the new `HostContext::enter_rule`
  (`EnterRule`, `EnterContext`, `IndentAction`) (#3787).
- `HostContext::tab_size` (`editor.tabSize`), used for tab stops and goal
  columns (#3787).

- `EditEngine::last_key_outcome`: reports whether the most recent key (or
  key sequence) was consumed by a complete command, is still pending on
  `Ctrl+K`'s second key, or matched no binding in this crate's grammar at
  all (`quadraui_text::KeyOutcome`) — the same contract as
  `quadraui-vim`'s `VimEngine::last_key_outcome`, so one bridge
  (`quadraui_editor::Keymap::last_key_outcome`) serves both (#3772).
- Published to crates.io: `readme`, `documentation`, `keywords`,
  `categories`, a declared `rust-version` floor and tarball `exclude`
  hygiene, plus the `LICENSE-MIT`/`LICENSE-APACHE` symlinks the packaged
  tarball needs (#3392).

### Changed

- Requires `quadraui-text` 0.2 (#4048).

- `Ctrl+Right` lands on the end of the word (VS Code's
  `cursorWordEndRight`) instead of the next word's start, `Ctrl+Left` skips
  a lone separator before a word, and both stop at a blank line.
  `Ctrl+Delete`/`Ctrl+Backspace` delete to that word edge, only a run of
  two or more blanks, or at a line edge only the line break (#3789).
- `Left`/`Right`/`Backspace`/`Delete` step by grapheme cluster, so a
  combining accent or a joined emoji is never split (#3789).
- `Ctrl+Up`/`Down`, `Ctrl+PageUp`/`PageDown`, `Alt+PageUp`/`PageDown` and
  `Alt+Left`/`Right` no longer move the cursor: they report
  `KeyOutcome::Unhandled`, leaving the viewport scroll or editor switch
  VS Code binds them to the host (#3789).
- `Up`/`Down`/`PageUp`/`PageDown` keep a goal column per cursor, so
  moving through a short or blank line no longer loses the column; any
  other key resets it (#3787).
- `Ctrl+]` brings an off-grid indentation to the next `indent_size` stop,
  leaves empty lines inside a multi-line selection empty, and keeps a
  selection's start in place when it begins at its line's indentation
  (VS Code's `ShiftCommand`) (#3787).

- `EditEngine` no longer derives `Copy`/`Eq`: tracking the running key
  sequence for `last_key_outcome` needs an owned `Vec`, which can't be
  `Copy`, and `quadraui_text::KeyOutcome` (one of its fields, transitively)
  isn't `Eq` either, only `PartialEq` (#3772).

### Fixed

- The `quadraui-text` path dependency now carries an explicit `version`
  requirement; a version-less path dependency fails `cargo package`'s
  and `cargo publish`'s registry resolution (#3392).
