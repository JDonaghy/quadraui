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

### Added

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

- `EditEngine` no longer derives `Copy`/`Eq`: tracking the running key
  sequence for `last_key_outcome` needs an owned `Vec`, which can't be
  `Copy`, and `quadraui_text::KeyOutcome` (one of its fields, transitively)
  isn't `Eq` either, only `PartialEq` (#3772).

### Fixed

- The `quadraui-text` path dependency now carries an explicit `version`
  requirement; a version-less path dependency fails `cargo package`'s
  and `cargo publish`'s registry resolution (#3392).
