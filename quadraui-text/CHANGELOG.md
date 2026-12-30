# Changelog

All notable changes to `quadraui-text` are documented in this file. The
format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

This file starts now, not retroactively -- `quadraui-text` has history
predating it (see `git log -- quadraui-text`); none of it is backfilled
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

- **`Modifiers` is `#[non_exhaustive]`.** A struct literal
  (`Modifiers { ctrl: true, ..Modifiers::default() }`) no longer compiles
  outside this crate. Use the new constants and builders instead:
  `Modifiers::NONE`/`SHIFT`/`CTRL`/`ALT`/`CMD`, combined with `|`
  (`Modifiers::CTRL | Modifiers::SHIFT`), or
  `Modifiers::NONE.with_ctrl(c).with_shift(s)` for runtime values. Reading
  and assigning the `pub` fields on an existing value still works, and
  `Modifiers::default()` is still `Modifiers::NONE`.
- `Effect::ModeChanged(String)` and `Effect::HostCommand(String, Vec<String>)`
  keep their string payloads in 0.2. The typed `ModeId`/`CommandId`
  constructors and accessors beside them stay the recommended way to build
  and read them; nothing about them was deprecated, so nothing is removed.

### Added

- `Modifiers::NONE`, `SHIFT`, `CTRL`, `ALT`, `CMD`, the `with_shift`/
  `with_ctrl`/`with_alt`/`with_cmd` builders, `Modifiers::union` (and
  `|`/`|=`) and `Modifiers::is_empty` (#4048).

- `next_grapheme_col`/`prev_grapheme_col`: the char column of the next
  or previous grapheme-cluster boundary on a line, so a motion or a
  one-character delete never splits a combining sequence or a joined
  emoji (#3789).
- `Effect::ExCommand`: a `:`-command line an engine's own text-collecting
  prompt gathered and submitted, distinct from `Effect::HostCommand` (a
  bare key chord the engine has no grammar of its own for), so a host can
  tell `:gd<CR>` apart from a bare `gd` keypress (#3772).
- `KeyOutcome`: whether a key (or, mid-chord, the key sequence ending in
  it) was dispatched to a complete command, is still pending on more
  keys, or matches no binding in an engine's own grammar at all —
  `KeyOutcome::Unhandled` names the full key sequence, for a host to run
  its own bindings (a leader key, a Lua mapping, a command the engine
  doesn't implement) for exactly the keys the engine declined (#3772).
- Published to crates.io: `readme`, `documentation`, `keywords`,
  `categories` and a declared `rust-version` floor, plus the
  `LICENSE-MIT`/`LICENSE-APACHE` symlinks the packaged tarball needs
  (#3392).

### Changed

- `Modifiers` is `#[non_exhaustive]` (#4048).
